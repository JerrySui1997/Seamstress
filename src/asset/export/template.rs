//! Portable output definitions. All packing is an export-boundary conversion.
use super::{
    super::{Channel, evaluator::EvaluatedSet},
    OutputMap,
};
use crate::pixels::Pixels;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    #[default]
    Png,
    Tga,
    Tiff,
    Jpeg,
    Psd,
}

impl OutputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Tga => "tga",
            Self::Tiff => "tif",
            Self::Jpeg => "jpg",
            Self::Psd => "psd",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputSemantic {
    Colour,
    #[default]
    Data,
    Normal,
    Height,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum Component {
    Channel {
        channel: Channel,
        #[serde(default)]
        component: u8,
        #[serde(default)]
        invert: bool,
    },
    Constant {
        value: f32,
    },
    /// Signed metres normalized with a recorded per-set min/max range.
    Height {
        #[serde(default)]
        invert: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputDefinition {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub semantic: OutputSemantic,
    pub channels: Vec<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<OutputMap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<OutputFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'_' | b'-'))
}

impl OutputDefinition {
    pub fn has_height(&self) -> bool {
        self.channels
            .iter()
            .any(|v| matches!(v, Component::Height { .. }))
    }

    pub fn validate(&self) -> Result<(), String> {
        if !valid_key(&self.id) {
            return Err("Output keys need 1–64 letters, digits, underscores or hyphens".into());
        }
        if self.label.chars().count() > 128 || self.label.chars().any(char::is_control) {
            return Err("Output labels need at most 128 printable characters".into());
        }
        if !(1..=4).contains(&self.channels.len()) {
            return Err("An output needs 1–4 components".into());
        }
        for source in &self.channels {
            match source {
                Component::Channel {
                    channel: Channel::Height,
                    ..
                } => {
                    return Err(
                        "Use the height source to normalize signed metres and record their range"
                            .into(),
                    );
                }
                Component::Channel { component, .. } if *component > 3 => {
                    return Err("Channel component must be 0–3".into());
                }
                Component::Constant { value }
                    if !value.is_finite() || !(0.0..=1.0).contains(value) =>
                {
                    return Err("Output constants must be finite values in 0–1".into());
                }
                _ => {}
            }
        }
        if self.bit_depth.is_some_and(|v| !matches!(v, 8 | 16)) {
            return Err("Output precision must be 8 or 16".into());
        }
        if self.bit_depth == Some(8) && self.has_height() {
            return Err("Outputs containing physical height require 16-bit precision".into());
        }
        if self.format == Some(OutputFormat::Psd) {
            return Err(
                "Choose PSD on the export job; it contains the selected maps as layers".into(),
            );
        }
        if self.semantic == OutputSemantic::Normal {
            if self.channels.len() != 3 {
                return Err("Normal outputs need RGB components".into());
            }
            for (index, source) in self.channels.iter().enumerate() {
                if !matches!(source,Component::Channel{channel:Channel::Normal,component,invert} if *component==index as u8 && (!*invert || index==1))
                {
                    return Err(
                        "Normal RGB must use normal components 0, 1, 2; only green may be inverted"
                            .into(),
                    );
                }
            }
        }
        if self.semantic == OutputSemantic::Height
            && (self.channels.len() != 1 || !self.has_height())
        {
            return Err("Height outputs need one normalized physical-height component".into());
        }
        if let Some(binding) = self.binding {
            let valid = match binding {
                OutputMap::BaseColor => {
                    self.semantic == OutputSemantic::Colour && matches!(self.channels.len(), 3 | 4)
                }
                OutputMap::Emission => {
                    self.semantic == OutputSemantic::Colour && self.channels.len() == 3
                }
                OutputMap::Normal => self.semantic == OutputSemantic::Normal,
                OutputMap::Height => self.semantic == OutputSemantic::Height,
                OutputMap::MetallicSmoothness => {
                    self.semantic == OutputSemantic::Data && self.channels.len() == 4
                }
                _ => self.semantic == OutputSemantic::Data && self.channels.len() == 1,
            };
            if !valid {
                return Err(format!(
                    "Output '{}' has incompatible semantics/components for {}",
                    self.id,
                    binding.key()
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputTemplate {
    pub version: u32,
    #[serde(default)]
    pub name: String,
    pub filename: String,
    pub outputs: Vec<OutputDefinition>,
}

fn channel(channel: Channel, component: u8) -> Component {
    Component::Channel {
        channel,
        component,
        invert: false,
    }
}

impl Default for OutputTemplate {
    fn default() -> Self {
        let outputs = OutputMap::ALL
            .into_iter()
            .map(|map| {
                let (semantic, channels) = match map {
                    OutputMap::BaseColor => (
                        OutputSemantic::Colour,
                        vec![
                            channel(Channel::BaseColor, 0),
                            channel(Channel::BaseColor, 1),
                            channel(Channel::BaseColor, 2),
                            channel(Channel::Opacity, 0),
                        ],
                    ),
                    OutputMap::Emission => (
                        OutputSemantic::Colour,
                        (0..3).map(|c| channel(Channel::Emission, c)).collect(),
                    ),
                    OutputMap::Normal => (
                        OutputSemantic::Normal,
                        (0..3).map(|c| channel(Channel::Normal, c)).collect(),
                    ),
                    OutputMap::Height => (
                        OutputSemantic::Height,
                        vec![Component::Height { invert: false }],
                    ),
                    OutputMap::MetallicSmoothness => (
                        OutputSemantic::Data,
                        vec![
                            channel(Channel::Metallic, 0),
                            Component::Constant { value: 0. },
                            Component::Constant { value: 0. },
                            Component::Channel {
                                channel: Channel::Roughness,
                                component: 0,
                                invert: true,
                            },
                        ],
                    ),
                    _ => (
                        OutputSemantic::Data,
                        vec![channel(
                            match map {
                                OutputMap::Roughness => Channel::Roughness,
                                OutputMap::Metallic => Channel::Metallic,
                                OutputMap::Occlusion => Channel::Occlusion,
                                _ => Channel::Opacity,
                            },
                            0,
                        )],
                    ),
                };
                OutputDefinition {
                    id: map.key().into(),
                    label: map.label().into(),
                    semantic,
                    channels,
                    binding: Some(map),
                    format: None,
                    bit_depth: None,
                    filename: None,
                }
            })
            .collect();
        Self {
            version: 1,
            name: "Standard material maps".into(),
            filename: "{map}".into(),
            outputs,
        }
    }
}

impl OutputTemplate {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("Unsupported export template version; expected 1".into());
        }
        if self.name.chars().count() > 128 || self.name.chars().any(char::is_control) {
            return Err("Export template name is too long or contains control characters".into());
        }
        if !(1..=32).contains(&self.outputs.len()) {
            return Err("A template needs 1–32 output maps".into());
        }
        let mut ids = BTreeSet::new();
        let mut bindings = BTreeSet::new();
        for output in &self.outputs {
            output.validate()?;
            if !ids.insert(output.id.to_ascii_lowercase()) {
                return Err(format!("Duplicate output key: {}", output.id));
            }
            if let Some(binding) = output.binding
                && !bindings.insert(binding)
            {
                return Err(format!("Duplicate material-map binding: {}", binding.key()));
            }
            self.filename_for(&output.id, "Texture set", 1, [16, 8])?;
        }
        Ok(())
    }

    pub fn filename_for(
        &self,
        id: &str,
        set: &str,
        set_id: u64,
        size: [u32; 2],
    ) -> Result<String, String> {
        let pattern = self
            .outputs
            .iter()
            .find(|o| o.id == id)
            .and_then(|o| o.filename.as_deref())
            .unwrap_or(&self.filename);
        let mut clean = String::new();
        for c in set.chars() {
            if c.is_alphanumeric() || c == '-' {
                clean.push(c);
            } else if !clean.is_empty() && !clean.ends_with('_') {
                clean.push('_');
            }
        }
        let clean = clean.trim_end_matches('_');
        let fallback = format!("set_{set_id}");
        let clean = if clean.is_empty() {
            fallback.as_str()
        } else {
            clean
        };
        let mut name = pattern.to_string();
        for (key, value) in [
            ("{map}", id.to_string()),
            ("{set}", clean.to_string()),
            ("{set_id}", set_id.to_string()),
            ("{width}", size[0].to_string()),
            ("{height}", size[1].to_string()),
        ] {
            name = name.replace(key, &value);
        }
        let reserved = name.split('.').next().unwrap_or("").to_ascii_uppercase();
        if name.is_empty()
            || name.encode_utf16().count() > 220
            || name.ends_with(['.', ' '])
            || name
                .chars()
                .any(|c| c.is_control() || "<>:\"/\\|?*{}".contains(c))
            || matches!(reserved.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (reserved.len() == 4
                && (reserved.starts_with("COM") || reserved.starts_with("LPT"))
                && matches!(reserved.as_bytes()[3], b'1'..=b'9'))
        {
            return Err("Output filename must be one safe non-reserved file stem; use {map}, {set}, {set_id}, {width} or {height}".into());
        }
        Ok(name)
    }
}

pub struct PackedOutput {
    pub pixels: Pixels,
    pub height_range: Option<[f32; 2]>,
    pub normal_convention: Option<&'static str>,
}

mod sampling;
pub(crate) use sampling::SourceSampler;
pub use sampling::pack_output;

pub const MAX_TEMPLATE_BYTES: u64 = 256 * 1024;

pub fn read_template(path: &std::path::Path) -> Result<OutputTemplate, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_TEMPLATE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_TEMPLATE_BYTES {
        return Err("Export template exceeds 256 KiB".into());
    }
    let template: OutputTemplate = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    template.validate()?;
    Ok(template)
}

pub fn save_template_new(path: &std::path::Path, template: &OutputTemplate) -> Result<(), String> {
    template.validate()?;
    let bytes = serde_json::to_vec_pretty(template).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_TEMPLATE_BYTES {
        return Err("Export template exceeds 256 KiB".into());
    }
    super::super::archive::write_atomic_new(path, &bytes)
}
