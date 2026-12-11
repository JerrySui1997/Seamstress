//! Validated export jobs, independent of authored texture-set settings.
use super::super::{AssetProject, TextureSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMap {
    BaseColor,
    Roughness,
    Metallic,
    Normal,
    Height,
    Occlusion,
    Emission,
    Opacity,
    MetallicSmoothness,
}

impl OutputMap {
    pub const ALL: [Self; 9] = [
        Self::BaseColor,
        Self::Roughness,
        Self::Metallic,
        Self::Normal,
        Self::Height,
        Self::Occlusion,
        Self::Emission,
        Self::Opacity,
        Self::MetallicSmoothness,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::BaseColor => "base_color",
            Self::Roughness => "roughness",
            Self::Metallic => "metallic",
            Self::Normal => "normal",
            Self::Height => "height",
            Self::Occlusion => "occlusion",
            Self::Emission => "emission",
            Self::Opacity => "opacity",
            Self::MetallicSmoothness => "metallic_smoothness",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BaseColor => "Base color",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
            Self::Normal => "Normal",
            Self::Height => "Height",
            Self::Occlusion => "Occlusion",
            Self::Emission => "Emission",
            Self::Opacity => "Opacity",
            Self::MetallicSmoothness => "Metallic / smoothness (packed)",
        }
    }
}

pub(super) fn validate_maps(maps: &[OutputMap]) -> Result<(), String> {
    if maps.is_empty() {
        return Err("Choose at least one output map".into());
    }
    let mut seen = BTreeSet::new();
    for map in maps {
        if !seen.insert(map) {
            return Err(format!("Duplicate output map: {}", map.key()));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_sets: Option<Vec<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maps: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_overrides: Vec<SetOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<super::template::OutputTemplate>,
    #[serde(default)]
    pub format: super::template::OutputFormat,
    #[serde(default = "default_quality")]
    pub jpeg_quality: u8,
    #[serde(default)]
    pub padding: super::padding::PaddingSettings,
}

fn default_quality() -> u8 {
    95
}
impl Default for ExportSelection {
    fn default() -> Self {
        Self {
            texture_sets: None,
            maps: None,
            set_overrides: vec![],
            template: None,
            format: super::template::OutputFormat::Png,
            jpeg_quality: default_quality(),
            padding: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetOverride {
    pub texture_set_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maps: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlannedOutput {
    pub definition: super::template::OutputDefinition,
    pub filename: String,
    pub format: super::template::OutputFormat,
    pub bit_depth: u8,
}

#[derive(Debug)]
pub struct PlannedSet<'a> {
    pub set: &'a TextureSet,
    pub resolution: [u32; 2],
    pub bit_depth: u8,
    pub maps: Vec<String>,
    pub outputs: Vec<PlannedOutput>,
    pub format: super::template::OutputFormat,
    pub jpeg_quality: u8,
    pub padding: super::padding::PaddingSettings,
    pub container: Option<String>,
}

fn validate_keys(
    keys: &[String],
    template: &super::template::OutputTemplate,
) -> Result<(), String> {
    if keys.is_empty() || keys.len() > 32 {
        return Err("Choose 1–32 output maps".into());
    }
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            return Err(format!("Duplicate output map: {key}"));
        }
        if !template.outputs.iter().any(|o| o.id == *key) {
            return Err(format!("Unknown output map: {key}"));
        }
    }
    Ok(())
}

impl super::ExportOptions<'_> {
    /// Resolve the entire job before GPU work or publication. Keep project and
    /// template ordering; selection-list order never changes material bindings.
    pub fn plan<'a>(&self, project: &'a AssetProject) -> Result<Vec<PlannedSet<'a>>, String> {
        use super::template::OutputFormat;
        self.validate()?;
        self.selection.padding.validate()?;
        if !(1..=100).contains(&self.selection.jpeg_quality) {
            return Err("JPEG quality must be 1–100".into());
        }
        if self.selection.format == OutputFormat::Psd && self.preset != "standard" {
            return Err(
                "PSD is a map container; choose the standard preset or individual images for Unity"
                    .into(),
            );
        }
        let template = self.selection.template.clone().unwrap_or_default();
        template.validate()?;
        let mut selected = BTreeSet::new();
        if let Some(ids) = &self.selection.texture_sets {
            if ids.is_empty() {
                return Err("Choose at least one texture set".into());
            }
            for id in ids {
                project.texture_set(*id)?;
                if !selected.insert(*id) {
                    return Err(format!("Duplicate texture set: {id}"));
                }
            }
        } else {
            selected.extend(project.texture_sets.iter().map(|set| set.id));
        }
        if selected.is_empty() {
            return Err("Choose at least one texture set".into());
        }
        let all = template
            .outputs
            .iter()
            .map(|o| o.id.clone())
            .collect::<Vec<_>>();
        let maps = self.selection.maps.as_deref().unwrap_or(&all);
        validate_keys(maps, &template)?;
        let mut overrides = BTreeSet::new();
        for item in &self.selection.set_overrides {
            if !selected.contains(&item.texture_set_id) {
                return Err(format!(
                    "Export override targets an unknown or unselected texture set: {}",
                    item.texture_set_id
                ));
            }
            if !overrides.insert(item.texture_set_id) {
                return Err(format!(
                    "Duplicate export override for texture set: {}",
                    item.texture_set_id
                ));
            }
            if let Some(size) = item.resolution {
                super::super::validate_resolution(size)?;
            }
            if let Some(bits) = item.bit_depth {
                super::validate_bit_depth(bits)?;
            }
            if let Some(keys) = &item.maps {
                validate_keys(keys, &template)?;
            }
        }
        let mut plan = Vec::new();
        for set in project
            .texture_sets
            .iter()
            .filter(|s| selected.contains(&s.id))
        {
            let over = self
                .selection
                .set_overrides
                .iter()
                .find(|o| o.texture_set_id == set.id);
            let resolution = over
                .and_then(|o| o.resolution)
                .or(self.resolution)
                .unwrap_or(set.resolution);
            let bit_depth = over.and_then(|o| o.bit_depth).unwrap_or(self.bit_depth);
            let keys = over.and_then(|o| o.maps.as_deref()).unwrap_or(maps);
            let container = if self.selection.format == OutputFormat::Psd {
                Some(format!(
                    "{}.psd",
                    template.filename_for("maps", &set.name, set.id, resolution)?
                ))
            } else {
                None
            };
            let mut filenames = BTreeSet::new();
            let mut outputs = Vec::new();
            for definition in template.outputs.iter().filter(|o| keys.contains(&o.id)) {
                let bits = if definition.has_height() {
                    16
                } else {
                    definition.bit_depth.unwrap_or(bit_depth)
                };
                let desired = definition.format.unwrap_or(self.selection.format);
                let format = if definition.format.is_none()
                    && ((desired == OutputFormat::Jpeg
                        && matches!(definition.channels.len(), 2 | 4))
                        || (matches!(desired, OutputFormat::Jpeg | OutputFormat::Tga)
                            && definition.has_height()))
                {
                    OutputFormat::Png
                } else {
                    desired
                };
                let filename = if let Some(name) = &container {
                    name.clone()
                } else {
                    super::codecs::validate_raster(
                        format,
                        bits,
                        definition.channels.len(),
                        self.selection.jpeg_quality,
                    )?;
                    let name = format!(
                        "{}.{}",
                        template.filename_for(&definition.id, &set.name, set.id, resolution)?,
                        format.extension()
                    );
                    if !filenames.insert(name.to_lowercase()) {
                        return Err(format!("Output filename collision: {name}"));
                    }
                    name
                };
                outputs.push(PlannedOutput {
                    definition: definition.clone(),
                    filename,
                    format,
                    bit_depth: if container.is_some() { bit_depth } else { bits },
                });
            }
            if container.is_some() {
                let definitions = outputs
                    .iter()
                    .map(|o| o.definition.clone())
                    .collect::<Vec<_>>();
                super::psd::estimated_size(resolution, &definitions, bit_depth)?;
            }
            plan.push(PlannedSet {
                set,
                resolution,
                bit_depth,
                maps: keys.to_vec(),
                outputs,
                format: self.selection.format,
                jpeg_quality: self.selection.jpeg_quality,
                padding: self.selection.padding,
                container,
            });
        }
        Ok(plan)
    }
}
