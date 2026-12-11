//! Ordered effects owned by a material layer's mask or content.

use super::{Channel, MaterialLayer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
mod curve;

pub const MAX_EFFECTS: usize = 32;
pub const MAX_PROJECT_EFFECTS: usize = 4096;
pub const MAX_CURVE_POINTS: usize = 16;
pub const MAX_RADIUS_UV: f32 = 1. / 32.;
fn default_radius() -> [f32; 2] {
    [4. / 1024.; 2]
}
fn default_frequency() -> f32 {
    8.
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveInterpolation {
    Linear,
    #[default]
    Smooth,
}
pub(crate) struct CurveSegment {
    pub range: [f32; 2],
    pub coefficients: [f32; 4],
    pub end: f32,
}
pub(crate) fn curve_segments(
    points: &[[f32; 2]],
    mode: CurveInterpolation,
) -> Result<Vec<CurveSegment>, String> {
    curve::compile(points, mode)
}
pub fn curve_preview(
    points: &[[f32; 2]],
    mode: CurveInterpolation,
    samples: usize,
) -> Vec<[f32; 2]> {
    let Ok(segments) = curve::compile(points, mode) else {
        return Vec::new();
    };
    let count = samples.clamp(2, 128);
    (0..count)
        .map(|index| {
            let x = points[0][0]
                + (points.last().unwrap()[0] - points[0][0]) * index as f32 / (count - 1) as f32;
            [x, curve::sample(&segments, x)]
        })
        .collect()
}
fn curve_identity() -> Vec<[f32; 2]> {
    vec![[0., 0.], [1., 1.]]
}

fn one() -> f32 {
    1.
}
fn enabled() -> bool {
    true
}
fn channels() -> BTreeSet<Channel> {
    [Channel::BaseColor].into()
}
fn unit_range() -> [f32; 2] {
    [0., 1.]
}
fn half() -> f32 {
    0.5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectScope {
    Mask,
    Content,
}
impl EffectScope {
    pub fn get(self, layer: &MaterialLayer) -> &[LayerEffect] {
        match self {
            Self::Mask => &layer.mask.effects,
            Self::Content => &layer.effects,
        }
    }
    pub fn get_mut(self, layer: &mut MaterialLayer) -> &mut Vec<LayerEffect> {
        match self {
            Self::Mask => &mut layer.mask.effects,
            Self::Content => &mut layer.effects,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaskSource {
    Image {
        image: String,
    },
    Selection {
        selection_id: u64,
    },
    MeshGenerator {
        generator: super::mesh_generators::Generator,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum MaskCombine {
    Replace = 0,
    #[default]
    Multiply = 1,
    Add = 2,
    Subtract = 3,
    Minimum = 4,
    Maximum = 5,
    Difference = 6,
}
impl MaskCombine {
    pub const ALL: [Self; 7] = [
        Self::Replace,
        Self::Multiply,
        Self::Add,
        Self::Subtract,
        Self::Minimum,
        Self::Maximum,
        Self::Difference,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Replace => "Replace",
            Self::Multiply => "Multiply",
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Minimum => "Minimum (intersect)",
            Self::Maximum => "Maximum (union)",
            Self::Difference => "Difference",
        }
    }
    pub fn sample(self, value: f32, source: f32) -> f32 {
        match self {
            Self::Replace => source,
            Self::Multiply => value * source,
            Self::Add => value + source,
            Self::Subtract => value - source,
            Self::Minimum => value.min(source),
            Self::Maximum => value.max(source),
            Self::Difference => (value - source).abs(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerEffect {
    pub id: u64,
    pub name: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default = "one")]
    pub opacity: f32,
    #[serde(default = "channels")]
    pub channels: BTreeSet<Channel>,
    pub operation: EffectOperation,
}
impl LayerEffect {
    pub fn new(id: u64, operation: EffectOperation) -> Self {
        Self {
            id,
            name: operation.label().into(),
            enabled: true,
            opacity: 1.,
            channels: channels(),
            operation,
        }
    }
    pub fn validate(&self, scope: EffectScope) -> Result<(), String> {
        if self.name.is_empty() || self.name.chars().count() > 128 || self.name.len() > 512 {
            return Err("Effect name must contain 1–128 characters".into());
        }
        if !self.opacity.is_finite() || !(0. ..=1.).contains(&self.opacity) {
            return Err("Effect opacity must be in 0–1".into());
        }
        if self.channels.is_empty()
            || (scope == EffectScope::Content && self.channels.contains(&Channel::Normal))
        {
            return Err(
                "Tone filters need colour or scalar channels; normal vectors are not supported"
                    .into(),
            );
        }
        if matches!(self.operation, EffectOperation::Hsl { .. })
            && (scope != EffectScope::Content
                || self
                    .channels
                    .iter()
                    .any(|c| !matches!(c, Channel::BaseColor | Channel::Emission)))
        {
            return Err(
                "Hue / saturation needs content colour channels (base color or emission)".into(),
            );
        }
        if matches!(self.operation, EffectOperation::Combine { .. }) && scope != EffectScope::Mask {
            return Err("Source combination belongs to the layer's mask effects".into());
        }
        if matches!(
            self.operation,
            EffectOperation::Dilate { .. } | EffectOperation::Erode { .. }
        ) && scope != EffectScope::Mask
        {
            return Err("Grow and shrink belong to mask effects".into());
        }
        if matches!(
            self.operation,
            EffectOperation::Sharpen { .. } | EffectOperation::Warp { .. }
        ) && scope != EffectScope::Content
        {
            return Err("Sharpen and warp belong to content effects".into());
        }
        self.operation.validate()
    }
    /// Heap payload only; owners account the effect vector's allocated slots.
    pub(crate) fn heap_bytes(&self) -> usize {
        self.name
            .capacity()
            .saturating_add(self.channels.len() * 64)
            .saturating_add(match &self.operation {
                EffectOperation::Curves { points, .. } => points.capacity() * 8,
                EffectOperation::Combine {
                    source: MaskSource::Image { image },
                    ..
                } => image.capacity(),
                EffectOperation::Warp { image, .. } => image.as_ref().map_or(0, String::capacity),
                _ => 0,
            })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectOperation {
    Sharpen {
        #[serde(default = "default_radius")]
        radius_uv: [f32; 2],
        #[serde(default = "one")]
        amount: f32,
    },
    Warp {
        #[serde(default = "default_radius")]
        displacement_uv: [f32; 2],
        #[serde(default = "default_frequency")]
        frequency: f32,
        #[serde(default)]
        seed: u32,
        #[serde(default)]
        image: Option<String>,
    },
    Blur {
        #[serde(default = "default_radius")]
        radius_uv: [f32; 2],
    },
    Dilate {
        #[serde(default = "default_radius")]
        radius_uv: [f32; 2],
    },
    Erode {
        #[serde(default = "default_radius")]
        radius_uv: [f32; 2],
    },
    Combine {
        source: MaskSource,
        #[serde(default)]
        mode: MaskCombine,
        #[serde(default)]
        inverted: bool,
    },
    Contrast {
        #[serde(default = "one")]
        contrast: f32,
        #[serde(default = "half")]
        pivot: f32,
        #[serde(default)]
        brightness: f32,
    },
    Hsl {
        #[serde(default)]
        hue_degrees: f32,
        #[serde(default = "one")]
        saturation: f32,
        #[serde(default)]
        lightness: f32,
    },
    Curves {
        #[serde(default = "curve_identity")]
        points: Vec<[f32; 2]>,
        #[serde(default)]
        interpolation: CurveInterpolation,
    },
    Levels {
        #[serde(default = "unit_range")]
        input: [f32; 2],
        #[serde(default = "one")]
        gamma: f32,
        #[serde(default = "unit_range")]
        output: [f32; 2],
    },
}
impl EffectOperation {
    pub fn validate_layer(
        &self,
        scope: EffectScope,
        operation: &super::MaterialOperation,
    ) -> Result<(), String> {
        if scope == EffectScope::Content
            && self.radius_uv().is_some()
            && matches!(
                operation,
                super::MaterialOperation::Group | super::MaterialOperation::Adjustment { .. }
            )
        {
            return Err("Spatial content filters require a Fill, Paint or Projection layer".into());
        }
        Ok(())
    }
    pub fn radius_uv(&self) -> Option<[f32; 2]> {
        match self {
            Self::Blur { radius_uv } | Self::Dilate { radius_uv } | Self::Erode { radius_uv } => {
                Some(*radius_uv)
            }
            Self::Sharpen { radius_uv, .. } => Some(*radius_uv),
            Self::Warp {
                displacement_uv, ..
            } => Some(*displacement_uv),
            _ => None,
        }
    }
    pub fn validate_sources(&self, project: &super::AssetProject) -> Result<(), String> {
        if matches!(
            self,
            Self::Combine {
                source: MaskSource::MeshGenerator { .. },
                ..
            }
        ) {
            return Err(
                "Mesh-aware masks require an explicit target texture set for validation".into(),
            );
        }
        self.validate_fixed_sources(project)
    }
    pub(crate) fn validate_sources_in_context(
        &self,
        project: &super::AssetProject,
        set: u64,
        context: super::mesh_generators::InputContext,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.validate_fixed_sources(project)?;
        if let Self::Combine {
            source: MaskSource::MeshGenerator { generator },
            ..
        } = self
        {
            super::mesh_generators::validate_source_inputs(
                project, set, generator, context, cancel,
            )?;
        }
        Ok(())
    }
    fn validate_fixed_sources(&self, project: &super::AssetProject) -> Result<(), String> {
        if let Self::Warp {
            image: Some(image), ..
        } = self
        {
            project.require_resource(image)?;
            if project.resources[image]
                .bytes
                .starts_with(super::sampling::MAGIC)
                || super::mesh_maps::is_blob(&project.resources[image].bytes)
            {
                return Err("Warp source must be an embedded image".into());
            }
        }
        if let Self::Combine { source, .. } = self {
            match source {
                MaskSource::Image { image } => {
                    project.require_resource(image)?;
                    if project.resources[image]
                        .bytes
                        .starts_with(super::sampling::MAGIC)
                        || super::mesh_maps::is_blob(&project.resources[image].bytes)
                    {
                        return Err(
                            "Mask source must be an image, not a captured material sample".into(),
                        );
                    }
                }
                MaskSource::Selection { selection_id } => {
                    if !project.selections.iter().any(|s| s.id == *selection_id) {
                        return Err("Unknown effect selection".into());
                    }
                }
                MaskSource::MeshGenerator { generator } => generator.validate()?,
            }
        }
        Ok(())
    }
    pub fn defaults(scope: EffectScope) -> Vec<Self> {
        let mut result = vec![
            Self::Levels {
                input: [0., 1.],
                gamma: 1.,
                output: [0., 1.],
            },
            Self::Curves {
                points: curve_identity(),
                interpolation: CurveInterpolation::Smooth,
            },
            Self::Contrast {
                contrast: 1.,
                pivot: 0.5,
                brightness: 0.,
            },
        ];
        if scope == EffectScope::Content {
            result.push(Self::Hsl {
                hue_degrees: 0.,
                saturation: 1.,
                lightness: 0.,
            });
            result.extend([
                Self::Blur {
                    radius_uv: default_radius(),
                },
                Self::Sharpen {
                    radius_uv: default_radius(),
                    amount: 1.,
                },
                Self::Warp {
                    displacement_uv: default_radius(),
                    frequency: default_frequency(),
                    seed: 0,
                    image: None,
                },
            ]);
        } else {
            result.extend(
                super::mesh_generators::Generator::defaults().map(|generator| Self::Combine {
                    source: MaskSource::MeshGenerator { generator },
                    mode: MaskCombine::Multiply,
                    inverted: false,
                }),
            );
            result.push(Self::Combine {
                source: MaskSource::Selection { selection_id: 0 },
                mode: MaskCombine::Multiply,
                inverted: false,
            });
            result.extend([
                Self::Blur {
                    radius_uv: default_radius(),
                },
                Self::Dilate {
                    radius_uv: default_radius(),
                },
                Self::Erode {
                    radius_uv: default_radius(),
                },
            ]);
        }
        result
    }
    pub fn key(&self) -> &'static str {
        match self {
            Self::Levels { .. } => "levels",
            Self::Curves { .. } => "curves",
            Self::Contrast { .. } => "contrast",
            Self::Hsl { .. } => "hsl",
            Self::Combine {
                source: MaskSource::MeshGenerator { generator },
                ..
            } => generator.key(),
            Self::Combine { .. } => "combine",
            Self::Blur { .. } => "blur",
            Self::Dilate { .. } => "dilate",
            Self::Erode { .. } => "erode",
            Self::Sharpen { .. } => "sharpen",
            Self::Warp { .. } => "warp",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Curves { .. } => "Curves",
            Self::Levels { .. } => "Levels",
            Self::Contrast { .. } => "Brightness / contrast",
            Self::Hsl { .. } => "Hue / saturation",
            Self::Combine {
                source: MaskSource::MeshGenerator { generator },
                ..
            } => generator.label(),
            Self::Combine { .. } => "Combine mask source",
            Self::Blur { .. } => "Blur",
            Self::Dilate { .. } => "Grow mask",
            Self::Erode { .. } => "Shrink mask",
            Self::Sharpen { .. } => "Sharpen",
            Self::Warp { .. } => "Warp",
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if let Some(radius) = self.radius_uv()
            && radius
                .iter()
                .any(|v| !v.is_finite() || !(0. ..=MAX_RADIUS_UV).contains(v))
        {
            return Err("Filter support must be finite, 0–1/32 of each texture dimension".into());
        }
        match self {
            Self::Sharpen { amount, .. } => {
                if !amount.is_finite() || !(0. ..=16.).contains(amount) {
                    return Err("Sharpen amount must be 0–16".into());
                }
            }
            Self::Warp {
                frequency, image, ..
            } => {
                if !frequency.is_finite() || !(1. ..=256.).contains(frequency) {
                    return Err("Warp noise frequency must be 1–256".into());
                }
                if image.as_ref().is_some_and(|s| {
                    s.len() != 64
                        || !s
                            .bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                }) {
                    return Err("Warp image must be a resource hash".into());
                }
            }
            Self::Blur { .. } | Self::Dilate { .. } | Self::Erode { .. } => {}
            Self::Combine { source, .. } => match source {
                MaskSource::Image { image }
                    if image.len() == 64
                        && image
                            .bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) => {}
                MaskSource::Selection { selection_id } if *selection_id != 0 => {}
                MaskSource::MeshGenerator { generator } => generator.validate()?,
                _ => return Err("Choose an embedded image or a saved face selection".into()),
            },
            Self::Contrast {
                contrast,
                pivot,
                brightness,
            } => {
                if !contrast.is_finite()
                    || !(0. ..=16.).contains(contrast)
                    || [pivot, brightness]
                        .iter()
                        .any(|v| !v.is_finite() || v.abs() > 1e6)
                {
                    return Err(
                        "Contrast must be 0–16; pivot and brightness must be finite channel values"
                            .into(),
                    );
                }
            }
            Self::Hsl {
                hue_degrees,
                saturation,
                lightness,
            } => {
                if !hue_degrees.is_finite()
                    || !(-180. ..=180.).contains(hue_degrees)
                    || !saturation.is_finite()
                    || !(0. ..=4.).contains(saturation)
                    || !lightness.is_finite()
                    || !(-1. ..=1.).contains(lightness)
                {
                    return Err(
                        "Hue must be −180–180 degrees, saturation 0–4 and lightness −1–1".into(),
                    );
                }
            }
            Self::Curves { points, .. } => curve::validate(points)?,
            Self::Levels {
                input,
                gamma,
                output,
            } => {
                if input
                    .iter()
                    .chain(output)
                    .any(|v| !v.is_finite() || v.abs() > 1e6)
                    || input[1] - input[0] < 1e-9
                    || !gamma.is_finite()
                    || !(0.01..=100.).contains(gamma)
                {
                    return Err("Levels need finite ordered input bounds, finite output bounds and gamma in 0.01–100".into());
                }
            }
        }
        Ok(())
    }
    pub fn sample(&self, value: f32) -> f32 {
        match self {
            Self::Sharpen { .. } | Self::Warp { .. } => value, // Spatial operations require a neighbourhood.
            Self::Blur { .. } | Self::Dilate { .. } | Self::Erode { .. } => value, // Spatial operations require a neighbourhood.
            Self::Combine { .. } => value, // Live sources require project/UV context.
            Self::Contrast {
                contrast,
                pivot,
                brightness,
            } => (value - pivot) * contrast + pivot + brightness,
            Self::Hsl { .. } => self.sample_rgb([value; 3])[0],
            Self::Curves {
                points,
                interpolation,
            } => curve::compile(points, *interpolation)
                .map_or(value, |segments| curve::sample(&segments, value)),
            Self::Levels {
                input,
                gamma,
                output,
            } => {
                output[0]
                    + (output[1] - output[0])
                        * ((value - input[0]) / (input[1] - input[0]))
                            .clamp(0., 1.)
                            .powf(1. / gamma)
            }
        }
    }
    /// HSL works on bounded linear RGB colour, never scalar data or normal vectors.
    pub fn sample_rgb(&self, value: [f32; 3]) -> [f32; 3] {
        let Self::Hsl {
            hue_degrees,
            saturation,
            lightness,
        } = self
        else {
            return value.map(|v| self.sample(v));
        };
        if *hue_degrees == 0. && *saturation == 1. && *lightness == 0. {
            return value;
        }
        let [r, g, b] = value.map(|v| v.clamp(0., 1.));
        let high = r.max(g).max(b);
        let low = r.min(g).min(b);
        let chroma = high - low;
        let l = (high + low) * 0.5;
        let mut h = 0.;
        let mut s = 0.;
        if chroma > 1e-7 {
            s = chroma / (1. - (2. * l - 1.).abs()).max(1e-7);
            h = if high == r {
                (g - b) / chroma
            } else if high == g {
                (b - r) / chroma + 2.
            } else {
                (r - g) / chroma + 4.
            };
        }
        h = (h + hue_degrees / 60.).rem_euclid(6.);
        s = (s * saturation).clamp(0., 1.);
        let l = (l + lightness).clamp(0., 1.);
        let c = (1. - (2. * l - 1.).abs()) * s;
        let x = c * (1. - ((h % 2.) - 1.).abs());
        let rgb = match h as u32 {
            0 => [c, x, 0.],
            1 => [x, c, 0.],
            2 => [0., c, x],
            3 => [0., x, c],
            4 => [x, 0., c],
            _ => [c, 0., x],
        };
        rgb.map(|v| v + l - c * 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::{EffectOperation, EffectScope, LayerEffect};
    use crate::{
        asset::{self, AssetProject, Mask},
        document::Document,
        session::EditorSession,
    };
    use serde_json::json;

    fn session() -> EditorSession {
        let mesh = asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "effects",
        )
        .unwrap();
        let mut document = Document::default();
        document
            .set_asset(AssetProject::new(mesh, [8, 8]).unwrap())
            .unwrap();
        EditorSession::new(document)
    }

    #[test]
    fn mesh_generator_edits_are_atomic_owned_undoable_and_v9_roundtrip() {
        use asset::mesh_maps::*;
        use sha2::{Digest, Sha256};
        use std::sync::Arc;
        let original = session();
        let mut project = original.document.asset.as_ref().unwrap().as_ref().clone();
        let bytes = encode_blob(MeshMapKind::Ao, [1, 1], &[[0.25, 0.25, 0.25, 1.]], &|| {
            false
        })
        .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(asset::Resource {
                name: "AO".into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        let (bounds_min, bounds_max) = project.mesh.bounds();
        let settings = MeshMapSettings {
            resolution: [1, 1],
            roles: vec![MeshMapKind::Ao],
            ..Default::default()
        };
        let binding = MeshMapBinding {
            resource: key,
            mesh_hash: project.mesh.sha256.clone(),
            texture_set_id: 1,
            material: 0,
            uv_set: 0,
            resolution: [1, 1],
            bounds_min,
            bounds_max,
            selection_sha256: None,
            provenance: MeshMapProvenance::Generated {
                algorithm_version: 1,
                source_revision: 0,
                settings: settings.clone(),
            },
        };
        let mut provider = asset::MaterialLayer::new(
            3,
            "Maps",
            asset::MaterialOperation::MeshMaps(MeshMapSource {
                settings,
                bindings: [(MeshMapKind::Ao, binding)].into(),
            }),
        );
        provider.channels.clear();
        project.texture_sets[0].layers = vec![
            asset::MaterialLayer::new(2, "Finish", asset::MaterialOperation::Fill),
            provider,
        ];
        let mut document = Document::default();
        document.set_asset(project).unwrap();
        let mut editor = EditorSession::new(document);
        let root = std::env::current_dir().unwrap();
        let before = editor.document.clone();
        let history = editor.history.counts();
        let params = json!({"expected_revision":0,"session_id":editor.session_id,"request_id":"generator-add","texture_set_id":1,"layer_id":2,"scope":"mask","operation":{"type":"combine","source":{"type":"mesh_generator","generator":{"kind":"cavity_dirt"}}}});
        let added = editor
            .command("asset.effect.add", params.clone(), &root)
            .unwrap()["effect_id"]
            .as_u64()
            .unwrap();
        assert_eq!(editor.history.counts(), (history.0 + 1, 0));
        let after = editor.document.clone();
        assert_eq!(
            asset::archive::project_version(after.asset.as_ref().unwrap()),
            9
        );
        assert_eq!(
            asset::archive::decode(&asset::archive::encode(&after).unwrap()).unwrap(),
            after
        );
        editor
            .command(
                "history.undo",
                json!({"expected_revision":editor.revision}),
                &root,
            )
            .unwrap();
        assert_eq!(editor.document, before);
        editor
            .command(
                "history.redo",
                json!({"expected_revision":editor.revision}),
                &root,
            )
            .unwrap();
        assert_eq!(editor.document, after);
        let revision = editor.revision;
        let counts = editor.history.counts();
        let mut invalid = params.clone();
        invalid["expected_revision"] = revision.into();
        invalid["request_id"] = "generator-missing-curvature".into();
        invalid["operation"]["source"]["generator"]["curvature_weight"] = 1.into();
        assert!(
            editor
                .command("asset.effect.add", invalid, &root)
                .unwrap_err()
                .contains("curvature")
        );
        assert_eq!(editor.document, after);
        assert_eq!(editor.revision, revision);
        assert_eq!(editor.history.counts(), counts);
        let copied=editor.command("asset.effect.duplicate",json!({"expected_revision":revision,"session_id":editor.session_id,"request_id":"generator-duplicate","texture_set_id":1,"layer_id":2,"scope":"mask","effect_id":added}),&root).unwrap()["effect_id"].as_u64().unwrap();
        assert_ne!(added, copied);
        editor.command("asset.effect.update",json!({"expected_revision":editor.revision,"session_id":editor.session_id,"request_id":"generator-copy-update","texture_set_id":1,"layer_id":2,"scope":"mask","effect_id":copied,"opacity":0.25}),&root).unwrap();
        let effects = &editor
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap()
            .mask
            .effects;
        assert_eq!(effects[0].opacity, 1.);
        assert_eq!(effects[1].opacity, 0.25);
        let mut content = params;
        content["expected_revision"] = editor.revision.into();
        content["request_id"] = "generator-wrong-scope".into();
        content["scope"] = "content".into();
        let unchanged = editor.document.clone();
        assert!(editor.command("asset.effect.add", content, &root).is_err());
        assert_eq!(editor.document, unchanged);
    }

    #[test]
    fn mask_keeps_owned_effect_identity_and_parameters_without_changing_old_empty_json() {
        assert!(
            serde_json::to_value(Mask::default())
                .unwrap()
                .get("effects")
                .is_none()
        );
        let effect = json!({"id":7,"name":"Tonal mask","enabled":true,"opacity":1.0,
            "channels":["base_color"],"operation":{"type":"levels","input":[0.25,0.75],"gamma":2.0,"output":[0.0,1.0]}});
        let mask: Mask = serde_json::from_value(
            json!({"selection":null,"image":null,"inverted":false,"strokes":[],"effects":[effect]}),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(mask).unwrap()["effects"],
            json!([effect])
        );
    }

    #[test]
    fn levels_edits_are_owned_independent_atomic_and_one_undo_with_receipts() {
        let mut editor = session();
        let root = std::env::current_dir().unwrap();
        let layer=editor.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Material","operation":{"type":"fill"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
        for scope in ["mask", "content"] {
            let before = editor.document.clone();
            let history = editor.history.counts();
            let revision = editor.revision;
            let params = json!({"expected_revision":revision,"session_id":editor.session_id,
                "request_id":format!("levels-{scope}"),"texture_set_id":1,"layer_id":layer,"scope":scope,
                "operation":{"type":"levels","input":[0.25,0.75],"gamma":2.0,"output":[0.0,1.0]}});
            let result = editor
                .command("asset.effect.add", params.clone(), &root)
                .unwrap();
            assert_eq!(editor.revision, revision + 1);
            assert_eq!(editor.history.counts(), (history.0 + 1, 0));
            let after = editor.document.clone();
            let value =
                serde_json::to_value(after.asset.as_ref().unwrap().layer(1, layer).unwrap())
                    .unwrap();
            let effects = if scope == "mask" {
                &value["mask"]["effects"]
            } else {
                &value["effects"]
            };
            assert_eq!(effects.as_array().unwrap().len(), 1);
            assert_eq!(effects[0]["id"], result["effect_id"]);
            assert_eq!(
                asset::archive::project_version(after.asset.as_ref().unwrap()),
                7
            );
            assert_eq!(
                editor
                    .command("asset.effect.add", params.clone(), &root)
                    .unwrap(),
                result
            );
            assert_eq!(editor.document, after);
            let mut invalid = params.clone();
            invalid["request_id"] = json!(format!("invalid-{scope}"));
            invalid["expected_revision"] = json!(editor.revision);
            invalid["operation"]["gamma"] = json!(0);
            assert!(editor.command("asset.effect.add", invalid, &root).is_err());
            assert_eq!(editor.document, after);
            editor
                .command(
                    "history.undo",
                    json!({"expected_revision":editor.revision}),
                    &root,
                )
                .unwrap();
            assert_eq!(editor.document, before);
            editor
                .command(
                    "history.redo",
                    json!({"expected_revision":editor.revision}),
                    &root,
                )
                .unwrap();
            assert_eq!(editor.document, after);
        }
    }

    #[test]
    fn levels_have_known_transfer_values_and_preserve_signed_physical_units() {
        let operation = EffectOperation::Levels {
            input: [0.25, 0.75],
            gamma: 2.,
            output: [0., 1.],
        };
        operation.validate().unwrap();
        for (input, expected) in [(0.1, 0.), (0.25, 0.), (0.375, 0.5), (0.75, 1.), (0.9, 1.)] {
            assert!((operation.sample(input) - expected).abs() < 1e-6);
        }
        let height = EffectOperation::Levels {
            input: [-0.01, 0.01],
            gamma: 1.,
            output: [-0.02, 0.02],
        };
        assert!((height.sample(-0.005) + 0.01).abs() < 1e-8);
        let mut normal = LayerEffect::new(1, operation);
        normal.channels = [asset::Channel::Normal].into();
        assert!(normal.validate(EffectScope::Content).is_err());
    }

    #[test]
    fn editable_curves_keep_knots_plateaus_and_signed_values_without_overshoot() {
        let curve:EffectOperation=serde_json::from_value(json!({"type":"curves","points":[[0,0],[0.3,0],[0.6,1],[1,1]],"interpolation":"smooth"})).unwrap();
        curve.validate().unwrap();
        for (x, y) in [(0., 0.), (0.3, 0.), (0.6, 1.), (1., 1.)] {
            assert!((curve.sample(x) - y).abs() < 1e-6);
        }
        let mut previous = 0.;
        for i in 0..=1000 {
            let value = curve.sample(i as f32 / 1000.);
            assert!((-1e-6..=1. + 1e-6).contains(&value));
            assert!(value + 1e-6 >= previous);
            previous = value;
        }
        let linear: EffectOperation = serde_json::from_value(
            json!({"type":"curves","points":[[-0.01,-0.02],[0.01,0.02]],"interpolation":"linear"}),
        )
        .unwrap();
        assert!((linear.sample(-0.005) + 0.01).abs() < 1e-7);
        assert_eq!(linear.sample(-1.), -0.02);
        assert_eq!(linear.sample(1.), 0.02);
        for points in [
            json!([[0, 0], [0, 1]]),
            json!([[1, 0], [0, 1]]),
            json!([[0, 0]]),
        ] {
            let invalid: EffectOperation = serde_json::from_value(
                json!({"type":"curves","points":points,"interpolation":"smooth"}),
            )
            .unwrap();
            assert!(invalid.validate().is_err());
        }
    }

    #[test]
    fn contrast_and_hsl_have_explicit_units_and_reject_incompatible_targets_atomically() {
        let contrast: EffectOperation = serde_json::from_value(
            json!({"type":"contrast","contrast":2,"pivot":0.5,"brightness":0.1}),
        )
        .unwrap();
        contrast.validate().unwrap();
        assert!((contrast.sample(0.25) - 0.1).abs() < 1e-6);
        assert!((contrast.sample(-0.5) + 1.4).abs() < 1e-6);
        let hsl: EffectOperation = serde_json::from_value(
            json!({"type":"hsl","hue_degrees":120,"saturation":1,"lightness":0}),
        )
        .unwrap();
        let green = hsl.sample_rgb([1., 0., 0.]);
        assert!(
            green
                .iter()
                .zip([0., 1., 0.])
                .all(|(a, b)| (*a - b).abs() < 1e-6)
        );
        let grey: EffectOperation =
            serde_json::from_value(json!({"type":"hsl","saturation":0,"lightness":0.1})).unwrap();
        assert!(
            grey.sample_rgb([1., 0., 0.])
                .iter()
                .all(|v| (*v - 0.6).abs() < 1e-6)
        );
        let mut editor = session();
        let root = std::env::current_dir().unwrap();
        let layer = editor.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Material","operation":{"type":"fill"}}), &root).unwrap()["selected_layer"].as_u64().unwrap();
        for (scope, channels) in [
            ("mask", json!(["base_color"])),
            ("content", json!(["height"])),
            ("content", json!(["normal"])),
        ] {
            let before = editor.document.clone();
            let history = editor.history.counts();
            let revision = editor.revision;
            assert!(editor.command("asset.effect.add", json!({"expected_revision":revision,"texture_set_id":1,"layer_id":layer,"scope":scope,"channels":channels,"operation":hsl}), &root).is_err());
            assert_eq!(editor.document, before);
            assert_eq!(editor.history.counts(), history);
            assert_eq!(editor.revision, revision);
        }
        editor.command("asset.effect.add", json!({"expected_revision":editor.revision,"texture_set_id":1,"layer_id":layer,"scope":"content","channels":["base_color","emission"],"operation":hsl}), &root).unwrap();
        for operation in [
            json!({"type":"contrast","contrast":-1}),
            json!({"type":"hsl","hue_degrees":181}),
            json!({"type":"hsl","saturation":-1}),
        ] {
            assert!(
                serde_json::from_value::<EffectOperation>(operation)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
    }

    #[test]
    fn disabled_effects_require_v7_and_downgraded_manifests_are_rejected() {
        use std::io::{Cursor, Read, Write};
        let mut editor = session();
        let root = std::env::current_dir().unwrap();
        let layer=editor.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Material","operation":{"type":"fill"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
        let legacy = asset::archive::project_version(editor.document.asset.as_ref().unwrap());
        editor.command("asset.effect.add",json!({"expected_revision":editor.revision,"texture_set_id":1,"layer_id":layer,"scope":"content","enabled":false,"operation":{"type":"levels"}}),&root).unwrap();
        let bytes = asset::archive::encode(&editor.document).unwrap();
        assert_eq!(
            asset::archive::project_version(editor.document.asset.as_ref().unwrap()),
            7
        );
        assert_eq!(asset::archive::decode(&bytes).unwrap(), editor.document);
        for version in [4, 5, 6] {
            let mut source = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut changed = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for index in 0..source.len() {
                let mut file = source.by_index(index).unwrap();
                let name = file.name().to_owned();
                let mut content = Vec::new();
                file.read_to_end(&mut content).unwrap();
                if name == "manifest.json" {
                    let mut manifest: serde_json::Value = serde_json::from_slice(&content).unwrap();
                    manifest["version"] = json!(version);
                    content = serde_json::to_vec(&manifest).unwrap();
                }
                changed
                    .start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                changed.write_all(&content).unwrap();
            }
            let changed = changed.finish().unwrap().into_inner();
            assert!(
                asset::archive::decode(&changed)
                    .unwrap_err()
                    .contains("version 7")
            );
        }
        std::sync::Arc::make_mut(editor.document.asset.as_mut().unwrap())
            .layer_mut(1, layer)
            .unwrap()
            .effects
            .clear();
        assert_eq!(
            asset::archive::project_version(editor.document.asset.as_ref().unwrap()),
            legacy
        );
    }

    #[test]
    fn unsupported_spatial_content_rejects_atomically_while_group_masks_and_tones_work() {
        let mut editor = session();
        let root = std::env::current_dir().unwrap();
        for operation in [
            json!({"type":"group"}),
            json!({"type":"adjustment","exposure":0.,"saturation":1.}),
        ] {
            let layer=editor.command("asset.layer.add",json!({"expected_revision":editor.revision,"texture_set_id":1,"name":"Composed source","operation":operation}),&root).unwrap()["selected_layer"].as_u64().unwrap();
            for kind in ["blur", "sharpen", "warp"] {
                let before = editor.document.clone();
                let counts = editor.history.counts();
                let revision = editor.revision;
                assert!(editor.command("asset.effect.add",json!({"expected_revision":revision,"texture_set_id":1,"layer_id":layer,"scope":"content","operation":{"type":kind}}),&root).unwrap_err().contains("Fill, Paint or Projection"));
                assert_eq!(editor.document, before);
                assert_eq!(editor.history.counts(), counts);
                assert_eq!(editor.revision, revision);
            }
            for (scope, kind) in [("mask", "blur"), ("content", "levels")] {
                editor.command("asset.effect.add",json!({"expected_revision":editor.revision,"texture_set_id":1,"layer_id":layer,"scope":scope,"operation":{"type":kind}}),&root).unwrap();
            }
        }
    }

    #[test]
    fn content_spatial_filters_keep_units_and_reject_morphology_or_unknown_images() {
        let blur: EffectOperation =
            serde_json::from_value(json!({"type":"blur","radius_uv":[0.01,0.02]})).unwrap();
        LayerEffect::new(1, blur)
            .validate(EffectScope::Content)
            .unwrap();
        for operation in [
            json!({"type":"sharpen","amount":1,"radius_uv":[0.01,0.01]}),
            json!({"type":"warp","displacement_uv":[0.01,0.02],"frequency":8,"seed":u32::MAX}),
        ] {
            let filter: EffectOperation = serde_json::from_value(operation).unwrap();
            LayerEffect::new(2, filter.clone())
                .validate(EffectScope::Content)
                .unwrap();
            assert!(
                LayerEffect::new(2, filter)
                    .validate(EffectScope::Mask)
                    .is_err()
            );
        }
        for kind in ["dilate", "erode"] {
            let operation: EffectOperation = serde_json::from_value(json!({"type":kind})).unwrap();
            assert!(
                LayerEffect::new(3, operation)
                    .validate(EffectScope::Content)
                    .is_err()
            );
        }
        let missing: EffectOperation =
            serde_json::from_value(json!({"type":"warp","image":"0".repeat(64)})).unwrap();
        missing.validate().unwrap();
        assert!(
            missing
                .validate_sources(session().document.asset.as_ref().unwrap())
                .is_err()
        );
    }

    #[test]
    fn spatial_mask_radii_are_bounded_and_independent_of_evaluation_resolution() {
        for kind in ["blur", "dilate", "erode"] {
            let operation: EffectOperation =
                serde_json::from_value(json!({"type":kind,"radius_uv":[0.01,0.02]})).unwrap();
            operation.validate().unwrap();
            assert_eq!(operation.radius_uv(), Some([0.01, 0.02]));
            for radius in [json!([-0.001, 0.]), json!([0., 0.04])] {
                let invalid: EffectOperation =
                    serde_json::from_value(json!({"type":kind,"radius_uv":radius})).unwrap();
                assert!(invalid.validate().is_err());
            }
        }
    }

    #[test]
    fn live_mask_sources_validate_references_and_participate_in_image_updates() {
        use crate::asset::{Resource, resources};
        use sha2::{Digest, Sha256};
        use std::sync::Arc;
        let mut editor = session();
        let root = std::env::current_dir().unwrap();
        let layer = editor.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Material","operation":{"type":"fill"}}), &root).unwrap()["selected_layer"].as_u64().unwrap();
        let operation: EffectOperation = serde_json::from_value(json!({"type":"combine","source":{"type":"image","image":"missing"},"mode":"difference"})).unwrap();
        let before = editor.document.clone();
        assert!(editor.command("asset.effect.add", json!({"expected_revision":editor.revision,"texture_set_id":1,"layer_id":layer,"scope":"mask","operation":operation}), &root).is_err());
        assert_eq!(editor.document, before);
        let mut keys = Vec::new();
        let project = Arc::make_mut(editor.document.asset.as_mut().unwrap());
        for value in [0.2, 0.8] {
            let bytes = crate::pixels::Pixels::new(8, 8, 4, [value, value, value, 1.].repeat(64))
                .unwrap()
                .png()
                .unwrap();
            let key = format!("{:x}", Sha256::digest(&bytes));
            project.resources.insert(
                key.clone(),
                Arc::new(Resource {
                    name: "Mask".into(),
                    sha256: key.clone(),
                    provenance: None,
                    bytes: Arc::new(bytes),
                }),
            );
            keys.push(key);
        }
        editor.command("asset.effect.add", json!({"expected_revision":editor.revision,"session_id":editor.session_id,"request_id":"combine-image","texture_set_id":1,"layer_id":layer,"scope":"mask","operation":{"type":"combine","source":{"type":"image","image":keys[0]},"mode":"difference"}}), &root).unwrap();
        let project = editor.document.asset.as_ref().unwrap();
        let uses = resources::image_uses(project, &keys[0], 0, 16, &|| false).unwrap();
        assert_eq!(uses.total_uses, 1);
        assert_eq!(
            serde_json::to_value(&uses.uses[0]).unwrap()["target"]["kind"],
            "mask_effect"
        );
        let replaced =
            resources::replacement_candidate(project, &keys[0], &keys[1], &|| false).unwrap();
        assert_eq!(replaced.replaced_uses, 1);
        let candidate = replaced.project.unwrap();
        assert_eq!(
            resources::image_uses(&candidate, &keys[0], 0, 16, &|| false)
                .unwrap()
                .total_uses,
            0
        );
        assert_eq!(
            resources::image_uses(&candidate, &keys[1], 0, 16, &|| false)
                .unwrap()
                .total_uses,
            1
        );
        assert_eq!(
            resources::image_uses(project, &keys[0], 0, 16, &|| false)
                .unwrap()
                .total_uses,
            1
        );
        assert!(resources::replacement_candidate(project, &keys[0], &keys[1], &|| true).is_err());
        let mut candidate = candidate;
        let warp_id = editor.document.next_id;
        candidate
            .layer_mut(1, layer)
            .unwrap()
            .effects
            .push(LayerEffect::new(
                warp_id,
                EffectOperation::Warp {
                    displacement_uv: super::default_radius(),
                    frequency: 8.,
                    seed: 0,
                    image: Some(keys[0].clone()),
                },
            ));
        let usage = resources::image_uses(&candidate, &keys[0], 0, 16, &|| false).unwrap();
        assert_eq!(usage.total_uses, 1);
        assert_eq!(
            serde_json::to_value(&usage.uses[0]).unwrap()["target"],
            json!({"kind":"content_effect","effect_id":warp_id})
        );
        let candidate = resources::replacement_candidate(&candidate, &keys[0], &keys[1], &|| false)
            .unwrap()
            .project
            .unwrap();
        assert_eq!(
            resources::image_uses(&candidate, &keys[0], 0, 16, &|| false)
                .unwrap()
                .total_uses,
            0
        );
        let mut saved = editor.document.clone();
        saved.set_asset(candidate).unwrap();
        assert_eq!(
            asset::archive::decode(&asset::archive::encode(&saved).unwrap()).unwrap(),
            saved
        );
    }

    #[test]
    fn effect_order_target_isolation_layer_duplication_and_archive_keep_independent_ids() {
        let mut editor = session();
        let root = std::env::current_dir().unwrap();
        let layer=editor.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Material","operation":{"type":"fill"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
        let original = editor
            .command(
                "asset.effect.add",
                json!({"expected_revision":editor.revision,
            "texture_set_id":1,"layer_id":layer,"scope":"mask","operation":{"type":"levels"}}),
                &root,
            )
            .unwrap()["effect_id"]
            .as_u64()
            .unwrap();
        let copy = editor
            .command(
                "asset.effect.duplicate",
                json!({"expected_revision":editor.revision,
            "texture_set_id":1,"layer_id":layer,"scope":"mask","effect_id":original}),
                &root,
            )
            .unwrap()["effect_id"]
            .as_u64()
            .unwrap();
        editor
            .command(
                "asset.effect.move",
                json!({"expected_revision":editor.revision,"texture_set_id":1,
            "layer_id":layer,"scope":"mask","effect_id":copy,"destination":0}),
                &root,
            )
            .unwrap();
        editor
            .command(
                "asset.effect.update",
                json!({"expected_revision":editor.revision,"texture_set_id":1,
            "layer_id":layer,"scope":"mask","effect_id":copy,"enabled":false,"opacity":0.5,
            "operation":{"type":"levels","gamma":2}}),
                &root,
            )
            .unwrap();
        let listed = editor
            .command(
                "asset.effect.list",
                json!({"texture_set_id":1,"layer_id":layer,"scope":"mask"}),
                &root,
            )
            .unwrap();
        assert_eq!(listed["effects"][0]["id"], copy);
        assert_eq!(listed["effects"][1]["id"], original);
        assert_eq!(listed["effects"][0]["enabled"], false);
        assert_eq!(listed["effects"][1]["operation"]["gamma"], 1.0);
        let before = editor.document.clone();
        assert!(
            editor
                .command(
                    "asset.effect.remove",
                    json!({"expected_revision":editor.revision,
            "texture_set_id":1,"layer_id":layer,"scope":"content","effect_id":copy}),
                    &root
                )
                .is_err()
        );
        assert_eq!(editor.document, before);
        let duplicated = editor
            .command(
                "asset.layer.duplicate",
                json!({"expected_revision":editor.revision,
            "texture_set_id":1,"layer_id":layer}),
                &root,
            )
            .unwrap()["selected_layer"]
            .as_u64()
            .unwrap();
        let project = editor.document.asset.as_ref().unwrap();
        let copied = &project.layer(1, duplicated).unwrap().mask.effects;
        assert_eq!(copied.len(), 2);
        assert_eq!(
            copied[0].operation,
            project.layer(1, layer).unwrap().mask.effects[0].operation
        );
        assert!(
            copied
                .iter()
                .all(|effect| effect.id != copy && effect.id != original)
        );
        let mut rebuilt = Document::default();
        rebuilt.set_asset(project.as_ref().clone()).unwrap();
        assert!(copied.iter().all(|effect| effect.id < rebuilt.next_id));
        let archive = asset::archive::encode(&editor.document).unwrap();
        assert_eq!(asset::archive::decode(&archive).unwrap(), editor.document);
    }
}
