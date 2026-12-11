//! Model-free, source-bound material reconstruction. All authoring computation is CPU-only.
use crate::{document::SourceAsset, pixels::Pixels};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

pub mod analysis;
pub mod export;
pub mod graph;
pub mod lines;
pub mod relief;
pub mod repair;
pub mod runtime;
pub mod stack;
mod structure;
pub mod surface;
pub mod surface_view;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialFamily {
    #[default]
    Auto,
    Roof,
    Masonry,
    Weave,
    Wood,
    Continuous,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionRole {
    #[default]
    Structural,
    Appearance,
    Unknown,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeProfile {
    Flat,
    #[default]
    Rounded,
    Cylindrical,
    Roof,
    Weave,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalysisSettings {
    pub family: MaterialFamily,
    pub periodic: bool,
    pub min_region_area: u32,
    pub edge_threshold: f32,
    pub expected_columns: Option<u32>,
    pub expected_rows: Option<u32>,
    pub analysis_limit: u32,
    pub seeds: Vec<Seed>,
    pub guides: Vec<BoundaryGuide>,
}
impl Default for AnalysisSettings {
    fn default() -> Self {
        Self {
            family: MaterialFamily::Auto,
            periodic: true,
            min_region_area: 48,
            edge_threshold: 0.12,
            expected_columns: None,
            expected_rows: None,
            analysis_limit: 1024,
            seeds: vec![],
            guides: vec![],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seed {
    pub x: u32,
    pub y: u32,
    pub id: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoundaryGuide {
    pub points: Vec<[f32; 2]>,
    pub radius: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionModifier {
    pub elevation: f32,
    pub amplitude: f32,
    pub profile: ShapeProfile,
    pub bevel: f32,
    pub tilt: [f32; 2],
    pub groove_depth: f32,
    pub groove_width: f32,
    pub smoothing: f32,
    pub detail: f32,
    pub variation: f32,
    pub line_weight: f32,
}
impl Default for RegionModifier {
    fn default() -> Self {
        Self {
            elevation: 0.35,
            amplitude: 0.25,
            profile: ShapeProfile::Rounded,
            bevel: 3.,
            tilt: [0., 0.],
            groove_depth: 0.,
            groove_width: 2.,
            smoothing: 0.2,
            detail: 0.,
            variation: 0.,
            line_weight: 1.,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub id: u32,
    pub name: String,
    pub role: RegionRole,
    pub group: Option<u32>,
    pub locked: bool,
    pub confidence: f32,
    pub modifier: Option<RegionModifier>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionGroup {
    pub id: u32,
    pub name: String,
    pub modifier: Option<RegionModifier>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlap {
    pub upper: u32,
    pub lower: u32,
    pub rect: [u32; 4],
    pub height: f32,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnalysisEvidence {
    pub orientation: f32,
    pub spacing: [Option<f32>; 2],
    pub confidence: f32,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternGraph {
    pub width: usize,
    pub height: usize,
    pub family: MaterialFamily,
    pub periodic: bool,
    pub labels: Arc<Vec<u32>>,
    pub confidence: Arc<Vec<f32>>,
    pub regions: Vec<Region>,
    pub groups: Vec<RegionGroup>,
    pub adjacency: Vec<[u32; 2]>,
    pub overlaps: Vec<Overlap>,
    pub next_id: u32,
    pub evidence: AnalysisEvidence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinePreset {
    #[default]
    StructuralInk,
    DetailedInk,
    SoftSketch,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineSettings {
    pub preset: LinePreset,
    pub boundaries: f32,
    pub height: f32,
    pub normal: f32,
    pub convex: f32,
    pub concave: f32,
    pub painted: f32,
    pub threshold: f32,
    pub width: f32,
    pub detail: f32,
    pub opacity: f32,
    pub colour: [f32; 3],
    pub retain_features: bool,
}
impl Default for LineSettings {
    fn default() -> Self {
        Self {
            preset: LinePreset::StructuralInk,
            boundaries: 1.,
            height: 0.5,
            normal: 0.4,
            convex: 0.2,
            concave: 0.4,
            painted: 0.,
            threshold: 0.2,
            width: 1.5,
            detail: 1.,
            opacity: 1.,
            colour: [0.06, 0.05, 0.04],
            retain_features: false,
        }
    }
}
impl LineSettings {
    pub fn preset(p: LinePreset) -> Self {
        let mut s = Self {
            preset: p,
            ..Self::default()
        };
        match p {
            LinePreset::StructuralInk => {}
            LinePreset::DetailedInk => {
                s.painted = 0.3;
                s.convex = 0.5;
                s.concave = 0.6;
                s.threshold = 0.12;
            }
            LinePreset::SoftSketch => {
                s.painted = 0.4;
                s.threshold = 0.1;
                s.width = 1.;
                s.opacity = 0.65;
            }
        }
        s
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReconstructionSettings {
    pub analysis: AnalysisSettings,
    pub modifier: RegionModifier,
    pub lines: LineSettings,
    pub relief_scale: f32,
    pub seed: u64,
    pub solve_iterations: u32,
    pub shading_detail: f32,
    pub imported_geometry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<surface::SurfaceSettings>,
}
impl Default for ReconstructionSettings {
    fn default() -> Self {
        Self {
            analysis: Default::default(),
            modifier: Default::default(),
            lines: Default::default(),
            relief_scale: 0.02,
            seed: 42,
            solve_iterations: 24,
            shading_detail: 0.,
            imported_geometry: false,
            surface: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repair {
    pub rect: [u32; 4],
    pub offset: [i32; 2],
    pub region: Option<u32>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BundleMetrics {
    pub elapsed_ms: u64,
    pub estimated_working_bytes: u64,
    pub regions: usize,
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<surface::SurfaceSummary>,
}
#[derive(Clone, Debug)]
pub struct MaterialBundle {
    pub graph: Arc<PatternGraph>,
    pub colour: Arc<Pixels>,
    pub height: Arc<Pixels>,
    pub normal: Arc<Pixels>,
    pub lines: Arc<Pixels>,
    pub ink: Arc<Pixels>,
    pub repair_mask: Arc<Pixels>,
    pub confidence: Arc<Pixels>,
    pub feature_masks: BTreeMap<String, Arc<Pixels>>,
    pub metrics: BundleMetrics,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredBundle {
    pub maps: BTreeMap<String, Arc<SourceAsset>>,
    pub settings_hash: String,
    pub algorithm: String,
    pub metrics: BundleMetrics,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReconstructionBranch {
    pub enabled: bool,
    pub input_hash: String,
    pub stack_hash: String,
    pub input: Arc<SourceAsset>,
    pub graph: Arc<PatternGraph>,
    pub settings: ReconstructionSettings,
    pub repairs: Vec<Repair>,
    pub bundle: Option<Arc<StoredBundle>>,
}

pub fn input_hash(image: &Pixels) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update((image.width as u64).to_le_bytes());
    h.update((image.height as u64).to_le_bytes());
    h.update((image.channels as u64).to_le_bytes());
    for v in &image.data {
        h.update(v.to_le_bytes());
    }
    format!("{:x}", h.finalize())
}
pub fn settings_hash(branch: &ReconstructionBranch) -> String {
    use sha2::{Digest, Sha256};
    let g = &branch.graph;
    let mut hash = Sha256::new();
    hash.update(
        serde_json::to_vec(&(
            &branch.input_hash,
            g.width,
            g.height,
            g.family,
            g.periodic,
            &g.regions,
            &g.groups,
            &g.adjacency,
            &g.overlaps,
            g.next_id,
            &g.evidence,
            &branch.settings,
            &branch.repairs,
        ))
        .unwrap_or_default(),
    );
    // Stream typed planes without expanding millions of JSON numbers into a buffer.
    for id in g.labels.iter() {
        hash.update(id.to_le_bytes());
    }
    for v in g.confidence.iter() {
        hash.update(v.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}
pub fn effective_modifier<'a>(
    region: &'a Region,
    graph: &'a PatternGraph,
    settings: &'a ReconstructionSettings,
) -> &'a RegionModifier {
    region
        .modifier
        .as_ref()
        .or_else(|| {
            region
                .group
                .and_then(|id| graph.groups.iter().find(|g| g.id == id))
                .and_then(|g| g.modifier.as_ref())
        })
        .unwrap_or(&settings.modifier)
}
pub fn cancelled(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Reconstruction cancelled or superseded".into())
    } else {
        Ok(())
    }
}

pub fn validate_modifier(m: &RegionModifier) -> Result<(), String> {
    for (v, lo, hi) in [
        (m.elevation, 0., 1.),
        (m.amplitude, 0., 1.),
        (m.bevel, 0., 1024.),
        (m.tilt[0], -1., 1.),
        (m.tilt[1], -1., 1.),
        (m.groove_depth, 0., 1.),
        (m.groove_width, 0., 1024.),
        (m.smoothing, 0., 1.),
        (m.detail, 0., 1.),
        (m.variation, 0., 1.),
        (m.line_weight, 0., 4.),
    ] {
        if !v.is_finite() || !(lo..=hi).contains(&v) {
            return Err("Region modifier is outside its supported range".into());
        }
    }
    Ok(())
}
pub fn validate_settings(s: &ReconstructionSettings) -> Result<(), String> {
    if let Some(surface) = &s.surface {
        if s.imported_geometry {
            return Err(
                "Representative surfaces and imported geometry are mutually exclusive".into(),
            );
        }
        surface::validate_settings(surface)?;
    }
    validate_modifier(&s.modifier)?;
    let a = &s.analysis;
    if !(64..=1024).contains(&a.analysis_limit)
        || !(1..=40_000_000).contains(&a.min_region_area)
        || !a.edge_threshold.is_finite()
        || !(0.0..=1.).contains(&a.edge_threshold)
        || a.expected_columns.is_some_and(|v| v == 0 || v > 4096)
        || a.expected_rows.is_some_and(|v| v == 0 || v > 4096)
        || a.seeds.len() > 16384
        || a.guides.len() > 1024
        || a.guides.iter().any(|g| {
            g.points.len() < 2
                || g.points.len() > 16384
                || !g.radius.is_finite()
                || !(0.5..=1024.).contains(&g.radius)
                || g.points.iter().flatten().any(|v| !v.is_finite())
        })
    {
        return Err("Analysis settings or guide limits are invalid".into());
    }
    for v in [
        s.lines.boundaries,
        s.lines.height,
        s.lines.normal,
        s.lines.convex,
        s.lines.concave,
        s.lines.painted,
        s.lines.detail,
    ] {
        if !v.is_finite() || !(0.0..=4.).contains(&v) {
            return Err("Line weight is outside 0..4".into());
        }
    }
    for (v, lo, hi) in [
        (s.relief_scale, 0.000001, 1.),
        (s.shading_detail, 0., 1.),
        (s.lines.threshold, 0., 1.),
        (s.lines.width, 0., 32.),
        (s.lines.opacity, 0., 1.),
    ] {
        if !v.is_finite() || !(lo..=hi).contains(&v) {
            return Err("Reconstruction setting is outside its supported range".into());
        }
    }
    if s.lines
        .colour
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.).contains(v))
        || s.solve_iterations > 128
    {
        return Err("Invalid line colour or solver iteration limit".into());
    }
    Ok(())
}
