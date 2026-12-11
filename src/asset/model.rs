use super::mesh::MeshAsset;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

fn validate_polygon(points: &[[f32; 2]]) -> Result<(), String> {
    if !(3..=256).contains(&points.len()) {
        return Err("Filled polygon needs 3–256 vertices".into());
    }
    for p in points {
        for v in p {
            unit(*v, "Polygon UV")?;
        }
    }
    fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f64 {
        (b[0] as f64 - a[0] as f64) * (c[1] as f64 - a[1] as f64)
            - (b[1] as f64 - a[1] as f64) * (c[0] as f64 - a[0] as f64)
    }
    fn on(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> bool {
        cross(a, b, p).abs() <= 1e-12
            && (0..2).all(|i| p[i] >= a[i].min(b[i]) && p[i] <= a[i].max(b[i]))
    }
    let n = points.len();
    let mut area = 0.0_f64;
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        if a == b {
            return Err("Filled polygon has a repeated adjacent vertex".into());
        }
        area += a[0] as f64 * b[1] as f64 - b[0] as f64 * a[1] as f64;
        for j in (i + 1)..n {
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            let c = points[j];
            let d = points[(j + 1) % n];
            let (x, y, z, w) = (
                cross(a, b, c),
                cross(a, b, d),
                cross(c, d, a),
                cross(c, d, b),
            );
            if (x * y < 0.0 && z * w < 0.0)
                || on(a, b, c)
                || on(a, b, d)
                || on(c, d, a)
                || on(c, d, b)
            {
                return Err("Filled polygon edges must not cross or touch".into());
            }
        }
    }
    if area.abs() <= 1e-12 {
        return Err("Filled polygon must enclose an area".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    BaseColor,
    Roughness,
    Metallic,
    Normal,
    Height,
    Occlusion,
    Emission,
    Opacity,
}

impl Channel {
    pub const ALL: [Self; 8] = [
        Self::BaseColor,
        Self::Roughness,
        Self::Metallic,
        Self::Normal,
        Self::Height,
        Self::Occlusion,
        Self::Emission,
        Self::Opacity,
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
        }
    }
    pub fn default_value(self) -> [f32; 4] {
        match self {
            Self::BaseColor => [0.5, 0.5, 0.5, 1.],
            Self::Roughness => [0.65, 0.65, 0.65, 1.],
            Self::Normal => [0., 0., 1., 1.],
            Self::Occlusion | Self::Opacity => [1.; 4],
            _ => [0., 0., 0., 1.],
        }
    }
    pub fn is_color(self) -> bool {
        matches!(self, Self::BaseColor | Self::Emission)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Add,
    Screen,
    Overlay,
    Subtract,
    Difference,
    Minimum,
    Maximum,
    Average,
    Exclusion,
}

impl BlendMode {
    pub const ALL: [Self; 11] = [
        Self::Normal,
        Self::Multiply,
        Self::Add,
        Self::Screen,
        Self::Overlay,
        Self::Subtract,
        Self::Difference,
        Self::Minimum,
        Self::Maximum,
        Self::Average,
        Self::Exclusion,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Add => "Add",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Subtract => "Subtract",
            Self::Difference => "Difference",
            Self::Minimum => "Minimum",
            Self::Maximum => "Maximum",
            Self::Average => "Average",
            Self::Exclusion => "Exclusion",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum NormalBlend {
    #[default]
    Reoriented,
    Whiteout,
    Linear,
    Replace,
}
impl NormalBlend {
    pub const ALL: [Self; 4] = [
        Self::Reoriented,
        Self::Whiteout,
        Self::Linear,
        Self::Replace,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Reoriented => "Reoriented",
            Self::Whiteout => "Whiteout",
            Self::Linear => "Linear",
            Self::Replace => "Replace",
        }
    }
}

/// Missing entries inherit layer mixing. Opacity multiplies the layer opacity.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelMixing {
    #[serde(default = "mixing_one")]
    pub opacity: f32,
    #[serde(default)]
    pub blend: Option<BlendMode>,
    #[serde(default)]
    pub normal_blend: NormalBlend,
}
fn mixing_one() -> f32 {
    1.
}
impl Default for ChannelMixing {
    fn default() -> Self {
        Self {
            opacity: 1.,
            blend: None,
            normal_blend: NormalBlend::Reoriented,
        }
    }
}
impl ChannelMixing {
    pub fn validate(self, channel: Channel) -> Result<(), String> {
        unit(self.opacity, "Channel opacity")?;
        if channel == Channel::Normal && self.blend.is_some() {
            return Err("Normal channels use normal_blend instead of scalar blend".into());
        }
        if channel != Channel::Normal && self.normal_blend != NormalBlend::Reoriented {
            return Err("normal_blend is only supported on the Normal channel".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resource {
    pub name: String,
    pub sha256: String,
    pub provenance: Option<String>,
    #[serde(skip)]
    pub bytes: Arc<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    pub id: u64,
    pub name: String,
    pub mesh_hash: String,
    pub triangles: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssetProject {
    pub mesh: Arc<MeshAsset>,
    pub texture_sets: Vec<TextureSet>,
    #[serde(default)]
    pub resources: BTreeMap<String, Arc<Resource>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resource_sources: BTreeMap<String, Vec<super::resources::ResourceSource>>,
    #[serde(default)]
    pub selections: Vec<Selection>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextureSet {
    pub id: u64,
    pub name: String,
    pub material: u32,
    pub resolution: [u32; 2],
    pub layers: Vec<MaterialLayer>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialLayer {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub parent: Option<u64>,
    pub opacity: f32,
    pub blend: BlendMode,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channel_mixing: BTreeMap<Channel, ChannelMixing>,
    pub channels: BTreeMap<Channel, [f32; 4]>,
    pub operation: MaterialOperation,
    #[serde(default)]
    pub mask: Mask,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<super::effects::LayerEffect>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub selection: Option<u64>,
    pub image: Option<String>,
    pub inverted: bool,
    pub strokes: Vec<Stroke>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<super::effects::LayerEffect>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MaterialOperation {
    Fill,
    MeshMaps(super::mesh_maps::MeshMapSource),
    Paint {
        #[serde(default)]
        strokes: Vec<Stroke>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<PaintBase>,
    },
    Projection {
        images: BTreeMap<Channel, String>,
        #[serde(
            default,
            skip_serializing_if = "super::object_projection::Mapping::is_uv"
        )]
        mapping: super::object_projection::Mapping,
        offset: [f32; 2],
        scale: [f32; 2],
        rotation: f32,
        repeat: bool,
    },
    Adjustment {
        exposure: f32,
        saturation: f32,
    },
    Group,
}

/// An immutable UV raster, evaluated lazily at the captured grid's texels.
/// The embedded source and placement reproduce its pixels without storing a
/// second full-resolution float image for each channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaintBase {
    pub resolution: [u32; 2],
    pub images: BTreeMap<Channel, String>,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
    pub rotation: f32,
    pub repeat: bool,
}

impl PaintBase {
    pub(crate) fn capture(layer: &MaterialLayer, resolution: [u32; 2]) -> Result<Self, String> {
        let MaterialOperation::Projection {
            images, mapping, offset, scale, rotation, repeat,
        } = &layer.operation else {
            return Err("Select a UV Projection layer to convert to Paint".into());
        };
        if !mapping.is_uv() {
            return Err("Convert to Paint supports UV Projection layers".into());
        }
        Ok(Self {
            resolution,
            images: images.clone(),
            offset: *offset,
            scale: *scale,
            rotation: *rotation,
            repeat: *repeat,
        })
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        super::stabilization::control::json::tree_storage::<Channel, String>(self.images.len())
            + self.images.values().map(String::capacity).sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintMode {
    #[default]
    Paint,
    Erase,
    Clone,
    CloneBelow,
    Smudge,
    Blur,
}
impl PaintMode {
    pub fn samples_material(self) -> bool {
        matches!(self, Self::CloneBelow | Self::Smudge | Self::Blur)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PressureResponse {
    pub enabled: bool,
    pub minimum: f32,
    pub exponent: f32,
}
impl Default for PressureResponse {
    fn default() -> Self {
        Self {
            enabled: true,
            minimum: 0.,
            exponent: 1.,
        }
    }
}
impl PressureResponse {
    pub fn response(&self, pressure: f32) -> f32 {
        if self.enabled {
            self.minimum + (1. - self.minimum) * pressure.powf(self.exponent)
        } else {
            1.
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrushDynamics {
    pub size_pressure: PressureResponse,
    pub flow_pressure: PressureResponse,
    pub follow_direction: bool,
    pub flow_jitter: f32,
    pub position_jitter: f32,
}
impl BrushDynamics {
    pub fn is_legacy(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub procedural_alpha: Option<super::procedural_alpha::AlphaGraph>,
    pub radius: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    pub spacing: f32,
    pub angle: f32,
    pub size_jitter: f32,
    pub angle_jitter: f32,
    pub seed: u64,
    pub alpha: Option<String>,
    pub channels: BTreeMap<Channel, [f32; 4]>,
    #[serde(default, skip_serializing_if = "BrushDynamics::is_legacy")]
    pub dynamics: BrushDynamics,
}
impl Default for Brush {
    fn default() -> Self {
        Self {
            procedural_alpha: None,
            radius: 16.,
            hardness: 0.7,
            opacity: 1.,
            flow: 1.,
            spacing: 0.2,
            angle: 0.,
            size_jitter: 0.,
            angle_jitter: 0.,
            seed: 0,
            alpha: None,
            channels: BTreeMap::from([(Channel::BaseColor, [0.8, 0.8, 0.8, 1.])]),
            dynamics: BrushDynamics::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceSample {
    pub triangle: u32,
    pub barycentric: [f32; 3],
    pub pressure: f32,
}

/// Authored tangent-disc reach. Depth is relative to effective stamp radius.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SurfaceBrushReach {
    pub same_component: bool,
    /// -1 disables normal culling; otherwise the normal dot must exceed this.
    pub normal_min_dot: f32,
    pub depth_radius: f32,
}
impl Default for SurfaceBrushReach {
    fn default() -> Self {
        Self {
            same_component: true,
            normal_min_dot: 0.1,
            depth_radius: 0.25,
        }
    }
}
impl SurfaceBrushReach {
    pub fn validate(&self) -> Result<(), String> {
        if !self.normal_min_dot.is_finite()
            || !(-1.0..1.0).contains(&self.normal_min_dot)
            || !self.depth_radius.is_finite()
            || !(0.0..=8.0).contains(&self.depth_radius)
        {
            return Err(
                "Surface reach needs normal dot in [-1,1) and depth/radius in [0,8]".into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceBrushPath {
    pub mesh_hash: String,
    #[serde(deserialize_with = "surface_brush_points")]
    pub points: Vec<SurfaceSample>,
    pub radius_world: f32,
    pub reach: SurfaceBrushReach,
}

fn surface_brush_points<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Vec<SurfaceSample>, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct StrictSample {
        triangle: u32,
        barycentric: [f32; 3],
        pressure: f32,
    }
    Ok(Vec::<StrictSample>::deserialize(input)?
        .into_iter()
        .map(|p| SurfaceSample {
            triangle: p.triangle,
            barycentric: p.barycentric,
            pressure: p.pressure,
        })
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectPlaneFrame {
    pub tangent: [f32; 3],
    pub bitangent: [f32; 3],
    pub normal: [f32; 3],
}
impl ObjectPlaneFrame {
    pub fn validate(&self) -> Result<(), String> {
        let t = glam::Vec3::from(self.tangent);
        let b = glam::Vec3::from(self.bitangent);
        let n = glam::Vec3::from(self.normal);
        if [t, b, n]
            .iter()
            .any(|v| !v.is_finite() || (v.length_squared() - 1.).abs() > 1e-4)
            || [t.dot(b), t.dot(n), b.dot(n)]
                .iter()
                .any(|v| v.abs() > 1e-4)
            || (t.cross(b).dot(n) - 1.).abs() > 1e-4
        {
            return Err("Brush frame must be finite, orthonormal and right-handed".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BrushAlignment {
    TangentPlane,
    FixedPlane { frame: ObjectPlaneFrame },
    CameraPlane,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "units", rename_all = "snake_case", deny_unknown_fields)]
pub enum BrushSizing {
    Object,
    Viewport,
    Texture,
}
impl BrushSizing {
    pub fn validate_brush(self, brush: &Brush) -> Result<(), String> {
        match self {
            Self::Object => validate_object_brush(brush),
            Self::Viewport => validate_bounded_brush(brush, "Logical-pixel"),
            Self::Texture => validate_brush(brush),
        }
    }
}
impl<'de> Deserialize<'de> for BrushAlignment {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let object = value
            .as_object()
            .ok_or_else(|| serde::de::Error::custom("Alignment must be an object"))?;
        match value["type"].as_str() {
            Some("tangent_plane") if object.len() == 1 => Ok(Self::TangentPlane),
            Some("camera_plane") if object.len() == 1 => Ok(Self::CameraPlane),
            Some("fixed_plane") if object.len() == 2 && object.contains_key("frame") => {
                let frame = serde_json::from_value(value["frame"].clone())
                    .map_err(serde::de::Error::custom)?;
                Ok(Self::FixedPlane { frame })
            }
            _ => Err(serde::de::Error::custom(
                "Alignment needs an exact supported mode and its required frame",
            )),
        }
    }
}
impl<'de> Deserialize<'de> for BrushSizing {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            units: String,
        }
        let wire = Wire::deserialize(d)?;
        match wire.units.as_str() {
            "object" => Ok(Self::Object),
            "viewport" => Ok(Self::Viewport),
            "texture" => Ok(Self::Texture),
            _ => Err(serde::de::Error::custom("Unknown brush sizing units")),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedBrushView {
    #[serde(deserialize_with = "strict_captured_camera")]
    pub camera: super::geometry::Camera,
    pub viewport: [u32; 2],
}
fn strict_captured_camera<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<super::geometry::Camera, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let fields = ["eye", "target", "up", "vertical_fov_degrees", "near", "far"];
    if value
        .as_object()
        .is_none_or(|o| o.keys().any(|k| !fields.contains(&k.as_str())))
    {
        return Err(serde::de::Error::custom("Unknown captured camera field"));
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SurfaceBrushFramePath {
    pub mesh_hash: String,
    pub points: Vec<SurfaceSample>,
    pub reach: SurfaceBrushReach,
    pub alignment: BrushAlignment,
    pub sizing: BrushSizing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<CapturedBrushView>,
}
impl<'de> Deserialize<'de> for SurfaceBrushFramePath {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            mesh_hash: String,
            #[serde(deserialize_with = "surface_brush_points")]
            points: Vec<SurfaceSample>,
            #[serde(deserialize_with = "strict_frame_reach")]
            reach: SurfaceBrushReach,
            alignment: BrushAlignment,
            sizing: BrushSizing,
            #[serde(default)]
            view: Option<CapturedBrushView>,
        }
        let value = serde_json::Value::deserialize(d)?;
        let present = value.get("view").is_some();
        let wire: Wire = serde_json::from_value(value).map_err(serde::de::Error::custom)?;
        if (matches!(wire.alignment, BrushAlignment::CameraPlane)
            || wire.sizing == BrushSizing::Viewport)
            != present
            || (present && wire.view.is_none())
        {
            return Err(serde::de::Error::custom(
                "Captured view is required exactly for camera-plane alignment or viewport sizing",
            ));
        }
        Ok(Self {
            mesh_hash: wire.mesh_hash,
            points: wire.points,
            reach: wire.reach,
            alignment: wire.alignment,
            sizing: wire.sizing,
            view: wire.view,
        })
    }
}

fn strict_frame_reach<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<SurfaceBrushReach, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Required {
        same_component: bool,
        normal_min_dot: f32,
        depth_radius: f32,
    }
    let v = Required::deserialize(d)?;
    Ok(SurfaceBrushReach {
        same_component: v.same_component,
        normal_min_dot: v.normal_min_dot,
        depth_radius: v.depth_radius,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "space", rename_all = "snake_case")]
pub enum StrokePath {
    /// Each point is [u, v, pressure], with lower-left UV origin.
    Uv {
        points: Vec<[f32; 3]>,
    },
    UvPolygon {
        points: Vec<[f32; 2]>,
    },
    Surface {
        mesh_hash: String,
        points: Vec<SurfaceSample>,
        radius_world: f32,
    },
    SurfaceBrush(SurfaceBrushPath),
    SurfaceBrushFrame(SurfaceBrushFramePath),
    UvStabilized(super::stabilization::UvStabilizedPath),
    SurfaceStabilized(super::stabilization::SurfaceStabilizedPath),
}

impl StrokePath {
    /// All mesh samples, including authoritative resolved dabs, without copies.
    pub fn surface_samples(&self) -> impl Iterator<Item = &SurfaceSample> {
        let dabs = match self {
            Self::SurfaceStabilized(path) => path.dabs.as_slice(),
            _ => &[],
        };
        self.surface_points()
            .into_iter()
            .flatten()
            .chain(dabs.iter().map(|dab| &dab.point))
    }

    pub fn surface_points_mut(&mut self) -> Option<&mut Vec<SurfaceSample>> {
        match self {
            Self::Surface { points, .. } => Some(points),
            Self::SurfaceBrush(path) => Some(&mut path.points),
            Self::SurfaceBrushFrame(path) => Some(&mut path.points),
            _ => None,
        }
    }
    pub fn surface_points(&self) -> Option<&[SurfaceSample]> {
        match self {
            Self::Surface { points, .. } => Some(points),
            Self::SurfaceBrush(path) => Some(&path.points),
            Self::SurfaceBrushFrame(path) => Some(&path.points),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<super::protection::StrokeProtection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub particles: Option<super::particles::ParticleStroke>,
    pub evaluator_version: u32,
    pub reference_resolution: [u32; 2],
    pub mode: PaintMode,
    pub brush: Brush,
    pub path: StrokePath,
    #[serde(default)]
    pub clone_offset: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projector: Option<super::projector::StrokeProjector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<super::sampling::StrokeSampling>,
}
impl Stroke {
    pub fn affected_channels(&self) -> impl Iterator<Item = Channel> + '_ {
        self.brush
            .channels
            .keys()
            .chain(
                self.projector
                    .iter()
                    .filter(|_| self.mode == PaintMode::Paint)
                    .flat_map(|p| p.settings.images.keys()),
            )
            .copied()
    }
}

impl MaterialLayer {
    pub fn new(id: u64, name: &str, operation: MaterialOperation) -> Self {
        Self {
            id,
            name: name.into(),
            enabled: true,
            parent: None,
            opacity: 1.,
            blend: BlendMode::Normal,
            channel_mixing: BTreeMap::new(),
            channels: Channel::ALL
                .into_iter()
                .filter(|_| !matches!(operation, MaterialOperation::MeshMaps(_)))
                .map(|c| (c, c.default_value()))
                .collect(),
            operation,
            mask: Mask::default(),
            effects: Vec::new(),
        }
    }
}

pub fn validate_resolution(resolution: [u32; 2]) -> Result<(), String> {
    if resolution.iter().any(|&v| v == 0 || v > 8192)
        || u64::from(resolution[0]) * u64::from(resolution[1]) > 40_000_000
    {
        return Err("Texture size must be 1–8192 per axis and at most 40 million pixels".into());
    }
    Ok(())
}

fn unit(value: f32, name: &str) -> Result<(), String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!("{name} must be in 0–1"));
    }
    Ok(())
}

pub fn validate_brush(brush: &Brush) -> Result<(), String> {
    validate_bounded_brush(brush, "Reference-texel")
}

fn validate_bounded_brush(brush: &Brush, unit: &str) -> Result<(), String> {
    if !brush.radius.is_finite() || !(0.01..=8192.).contains(&brush.radius) {
        return Err(format!("{unit} brush radius must be in 0.01–8192"));
    }
    validate_brush_common(brush)
}

pub fn validate_object_brush(brush: &Brush) -> Result<(), String> {
    if !brush.radius.is_finite() || brush.radius <= 0. || !brush.radius.recip().is_finite() {
        return Err("Object brush radius must be positive with a finite reciprocal".into());
    }
    validate_brush_common(brush)
}

fn validate_brush_common(brush: &Brush) -> Result<(), String> {
    for response in [&brush.dynamics.size_pressure, &brush.dynamics.flow_pressure] {
        unit(response.minimum, "Pressure minimum")?;
        if !response.exponent.is_finite() || !(0.1..=8.).contains(&response.exponent) {
            return Err("Pressure exponent must be between 0.1 and 8".into());
        }
    }
    unit(brush.dynamics.flow_jitter, "Flow variation")?;
    unit(brush.dynamics.position_jitter, "Position variation")?;
    if !brush.spacing.is_finite()
        || !(0.01..=4.0).contains(&brush.spacing)
        || !brush.angle.is_finite()
    {
        return Err("Brush radius, angle or spacing is invalid".into());
    }
    for (v, n) in [
        (brush.hardness, "Hardness"),
        (brush.opacity, "Opacity"),
        (brush.flow, "Flow"),
        (brush.size_jitter, "Size jitter"),
        (brush.angle_jitter, "Angle jitter"),
    ] {
        unit(v, n)?;
    }
    if let Some(graph) = &brush.procedural_alpha {
        graph.validate()?;
    }
    validate_channels(&brush.channels)?;
    Ok(())
}

fn validate_channels(channels: &BTreeMap<Channel, [f32; 4]>) -> Result<(), String> {
    for (channel, value) in channels {
        let range = match channel {
            Channel::Height | Channel::Normal => -1.0..=1.0,
            Channel::Emission => 0.0..=64.0,
            _ => 0.0..=1.0,
        };
        if value.iter().any(|v| !v.is_finite()) || value[..3].iter().any(|v| !range.contains(v)) {
            return Err(format!("Invalid {} channel value", channel.key()));
        }
        unit(value[3], "Channel alpha")?;
        if *channel == Channel::Normal && value[..3].iter().map(|v| v * v).sum::<f32>() < 0.000001 {
            return Err("Normal direction must be nonzero".into());
        }
    }
    Ok(())
}

impl AssetProject {
    pub fn new(mesh: MeshAsset, resolution: [u32; 2]) -> Result<Self, String> {
        mesh.validate()?;
        validate_resolution(resolution)?;
        let materials = mesh
            .triangles
            .iter()
            .map(|t| t.material)
            .collect::<std::collections::BTreeSet<_>>();
        let texture_sets = materials
            .into_iter()
            .enumerate()
            .map(|(i, material)| TextureSet {
                id: i as u64 + 1,
                name: mesh.materials[material as usize].clone(),
                material,
                resolution,
                layers: vec![],
            })
            .collect();
        Ok(Self {
            mesh: Arc::new(mesh),
            texture_sets,
            resources: BTreeMap::new(),
            resource_sources: BTreeMap::new(),
            selections: vec![],
        })
    }

    pub fn texture_set(&self, id: u64) -> Result<&TextureSet, String> {
        self.texture_sets
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| "Unknown texture set".into())
    }
    pub fn texture_set_mut(&mut self, id: u64) -> Result<&mut TextureSet, String> {
        self.texture_sets
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| "Unknown texture set".into())
    }
    pub fn layer(&self, set: u64, id: u64) -> Result<&MaterialLayer, String> {
        self.texture_set(set)?
            .layers
            .iter()
            .find(|l| l.id == id)
            .ok_or_else(|| "Unknown material layer".into())
    }
    pub fn layer_mut(&mut self, set: u64, id: u64) -> Result<&mut MaterialLayer, String> {
        self.texture_set_mut(set)?
            .layers
            .iter_mut()
            .find(|l| l.id == id)
            .ok_or_else(|| "Unknown material layer".into())
    }

    pub fn validate(&self, next_id: u64) -> Result<(), String> {
        self.validate_cancellable(next_id, &|| false)
    }
    pub(crate) fn validate_cancellable(
        &self,
        next_id: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.validate_with_work(
            next_id,
            cancel,
            &super::stabilization::control::Counters::default(),
            &Default::default(),
        )
    }
    pub(crate) fn validate_with_work(
        &self,
        next_id: u64,
        cancel: &dyn Fn() -> bool,
        counters: &super::stabilization::control::Counters,
        scratch: &super::stabilization::control::ScratchBudget,
    ) -> Result<(), String> {
        self.validate_with_work_in_context(
            next_id,
            cancel,
            counters,
            scratch,
            super::mesh_generators::InputContext::Authored,
        )
    }
    pub(crate) fn validate_with_work_in_context(
        &self,
        next_id: u64,
        cancel: &dyn Fn() -> bool,
        counters: &super::stabilization::control::Counters,
        scratch: &super::stabilization::control::ScratchBudget,
        context: super::mesh_generators::InputContext,
    ) -> Result<(), String> {
        self.mesh.validate_cancellable(cancel)?;
        if self.texture_sets.is_empty()
            || self.texture_sets.len() > 128
            || self.resources.len() > 4096
            || self.selections.len() > 4096
        {
            return Err("Asset project exceeds texture set/resource/selection limits".into());
        }
        super::resources::validate_sources(self, cancel)?;
        let mut ids = super::stabilization::control::ScratchSet::new(Some(scratch))?;
        let mut insert_id = |id| {
            if id == 0 || id >= next_id || !ids.insert(id)? {
                Err("Invalid or duplicate asset identity".to_string())
            } else {
                Ok(())
            }
        };
        for selection in &self.selections {
            if cancel() {
                return Err("Stroke preparation cancelled".into());
            }
            insert_id(selection.id)?;
            if selection.mesh_hash != self.mesh.sha256
                || selection
                    .triangles
                    .iter()
                    .any(|&t| t as usize >= self.mesh.triangles.len())
            {
                return Err("Selection has a stale mesh binding".into());
            }
        }
        let mut point_count = 0usize;
        let mut effect_count = 0usize;
        for (set_index, set) in self.texture_sets.iter().enumerate() {
            insert_id(set.id)?;
            validate_resolution(set.resolution)?;
            if set.material as usize >= self.mesh.materials.len()
                || self.texture_sets[..set_index]
                    .iter()
                    .any(|previous| previous.material == set.material)
                || set.layers.len() > 128
            {
                return Err("Invalid texture set material or layer count".into());
            }
            for layer in &set.layers {
                if cancel() {
                    return Err("Stroke preparation cancelled".into());
                }
                let painted = match &layer.operation {
                    MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
                    _ => &[],
                };
                for stroke in layer.mask.strokes.iter().chain(painted) {
                    if let Some(particles) = &stroke.particles {
                        let capture = particles
                            .capture
                            .as_ref()
                            .ok_or("Prepare particle trajectories before committing")?;
                        if capture.texture_set_id != set.id {
                            return Err(
                                "Particle capture belongs to a different texture set".into()
                            );
                        }
                        point_count = point_count.saturating_add(capture.dabs.len());
                    }
                    if let StrokePath::SurfaceStabilized(path) = &stroke.path {
                        for dab in &path.dabs {
                            if cancel() {
                                return Err("Stroke preparation cancelled".into());
                            }
                            if self
                                .mesh
                                .triangles
                                .get(dab.point.triangle as usize)
                                .is_none_or(|triangle| triangle.material != set.material)
                            {
                                return Err(
                                    "Resolved dab belongs to a different texture-set material"
                                        .into(),
                                );
                            }
                        }
                    }
                    let count = match &stroke.path {
                        StrokePath::Uv { points } => points.len(),
                        StrokePath::UvPolygon { points } => points.len(),
                        StrokePath::Surface { points, .. } => points.len(),
                        StrokePath::SurfaceBrush(path) => path.points.len(),
                        StrokePath::SurfaceBrushFrame(path) => path.points.len(),
                        StrokePath::UvStabilized(path) => path.input.len() + path.dabs.len(),
                        StrokePath::SurfaceStabilized(path) => path.input.len() + path.dabs.len(),
                    };
                    point_count = point_count.saturating_add(count);
                    if point_count > 1_000_000 {
                        return Err("Project exceeds one million authored stroke points".into());
                    }
                }
                insert_id(layer.id)?;
                for scope in [
                    super::effects::EffectScope::Mask,
                    super::effects::EffectScope::Content,
                ] {
                    let effects = scope.get(layer);
                    effect_count = effect_count.saturating_add(effects.len());
                    if effects.len() > super::effects::MAX_EFFECTS
                        || effect_count > super::effects::MAX_PROJECT_EFFECTS
                    {
                        return Err("Effect stack exceeds 32 per scope or 4096 per project".into());
                    }
                    for effect in effects {
                        if cancel() {
                            return Err("Effect validation cancelled".into());
                        }
                        insert_id(effect.id)?;
                        effect.validate(scope)?;
                        effect
                            .operation
                            .validate_sources_in_context(self, set.id, context, cancel)?;
                        effect.operation.validate_layer(scope, &layer.operation)?;
                    }
                }
                unit(layer.opacity, "Layer opacity")?;
                for (&channel, &mixing) in &layer.channel_mixing {
                    mixing.validate(channel)?;
                }
                validate_channels(&layer.channels)?;
                let mut parent = layer.parent;
                let mut ancestors = [0u64; 16];
                ancestors[0] = layer.id;
                let mut count = 1;
                while let Some(id) = parent {
                    if count == ancestors.len() || ancestors[..count].contains(&id) {
                        return Err("Layer group cycle or nesting limit".into());
                    }
                    ancestors[count] = id;
                    count += 1;
                    let group = set
                        .layers
                        .iter()
                        .find(|l| l.id == id)
                        .ok_or("Missing parent group")?;
                    if !matches!(group.operation, MaterialOperation::Group) {
                        return Err("Layer parent must be a group".into());
                    }
                    parent = group.parent;
                }
                if layer
                    .mask
                    .selection
                    .is_some_and(|id| !self.selections.iter().any(|s| s.id == id))
                {
                    return Err("Unknown mask selection".into());
                }
                if let Some(image) = &layer.mask.image {
                    self.require_resource(image)?;
                }
                self.validate_strokes_with_work(&layer.mask.strokes, cancel, counters)?;
                if layer.mask.strokes.iter().any(|s| s.mode.samples_material()) {
                    return Err(
                        "Material sampling modes require a Paint content stroke, not a mask stroke"
                            .into(),
                    );
                }
                match &layer.operation {
                    MaterialOperation::MeshMaps(source) => {
                        if !layer.channels.is_empty()
                            || !layer.channel_mixing.is_empty()
                            || !layer.effects.is_empty()
                            || layer.mask != Mask::default()
                        {
                            return Err("Mesh maps are geometry data; beauty channels, masks and effects are unavailable".into());
                        }
                        super::mesh_maps::validate_source(self, set, source, cancel)?;
                    }
                    MaterialOperation::Paint { strokes, base } => {
                        self.validate_strokes_with_work(strokes, cancel, counters)?;
                        if let Some(base) = base {
                            super::validate_resolution(base.resolution)?;
                            self.validate_uv_images(
                                &base.images,
                                base.offset,
                                base.scale,
                                base.rotation,
                            )?;
                        }
                    }
                    MaterialOperation::Projection {
                        images,
                        mapping,
                        offset,
                        scale,
                        rotation,
                        ..
                    } => {
                        mapping.validate()?;
                        self.validate_uv_images(images, *offset, *scale, *rotation)?;
                    }
                    MaterialOperation::Adjustment {
                        exposure,
                        saturation,
                    } if (!exposure.is_finite()
                        || !saturation.is_finite()
                        || !(-16.0..=16.0).contains(exposure)
                        || !(0.0..=4.0).contains(saturation)) =>
                    {
                        return Err("Adjustment settings exceed range".into());
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn validate_uv_images(
        &self,
        images: &BTreeMap<Channel, String>,
        offset: [f32; 2],
        scale: [f32; 2],
        rotation: f32,
    ) -> Result<(), String> {
        if images.is_empty()
            || offset.iter().chain(&scale).any(|v| !v.is_finite())
            || scale.iter().any(|v| v.abs() < 0.000001)
            || !rotation.is_finite()
        {
            return Err("Projection or Paint base needs finite, nonzero scale and images".into());
        }
        for image in images.values() {
            self.require_resource(image)?;
        }
        Ok(())
    }

    pub(super) fn require_resource(&self, key: &str) -> Result<(), String> {
        if !self.resources.contains_key(key) {
            return Err(format!("Missing image resource {key}"));
        }
        if super::mesh_maps::is_blob(&self.resources[key].bytes) {
            return Err("Geometry mesh-map data cannot be used as an ordinary image".into());
        }
        Ok(())
    }

    pub fn validate_strokes(&self, strokes: &[Stroke]) -> Result<(), String> {
        self.validate_strokes_cancellable(strokes, &|| false)
    }
    pub(crate) fn validate_strokes_cancellable(
        &self,
        strokes: &[Stroke],
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.validate_strokes_with_work(
            strokes,
            cancel,
            &super::stabilization::control::Counters::default(),
        )
    }
    pub(crate) fn validate_strokes_with_work(
        &self,
        strokes: &[Stroke],
        cancel: &dyn Fn() -> bool,
        counters: &super::stabilization::control::Counters,
    ) -> Result<(), String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        if strokes.len() > 100_000 {
            return Err("Stroke count limit reached".into());
        }
        for stroke in strokes {
            if cancel() {
                return Err("Stroke preparation cancelled".into());
            }
            if !matches!(stroke.evaluator_version, 1 | 2) {
                return Err("Unsupported stroke evaluator version".into());
            }
            if let StrokePath::SurfaceBrush(path) = &stroke.path {
                if stroke.evaluator_version != 2 {
                    return Err("Surface brush reach requires evaluator version 2".into());
                }
                path.reach.validate()?;
            }
            validate_resolution(stroke.reference_resolution)?;
            let brush = &stroke.brush;
            if !brush.dynamics.is_legacy() && matches!(stroke.path, StrokePath::UvPolygon { .. }) {
                return Err("Filled polygons require default brush dynamics. Choose Reset dynamics, then apply the polygon again.".into());
            }
            if !brush.dynamics.is_legacy() && stroke.evaluator_version == 1 {
                return Err("Brush dynamics require evaluator version 2 and a brush path".into());
            }
            match &stroke.path {
                StrokePath::SurfaceBrushFrame(path) => path.sizing.validate_brush(brush)?,
                StrokePath::SurfaceStabilized(path) => match &path.footprint {
                    super::stabilization::StabilizedFootprint::Explicit { sizing, .. } => {
                        sizing.validate_brush(brush)?
                    }
                    _ => validate_brush(brush)?,
                },
                _ => validate_brush(brush)?,
            }
            if matches!(stroke.path, StrokePath::UvPolygon { .. }) && brush.alpha.is_some() {
                return Err("Filled polygons do not support brush alpha; clear it first".into());
            }
            if let Some(alpha) = &brush.alpha {
                self.require_resource(alpha)?;
            }
            if let Some(particles) = &stroke.particles {
                particles.validate(self, stroke, cancel)?;
            }
            if let Some(protection) = &stroke.protection {
                if stroke.evaluator_version != 2 {
                    return Err("Paint protection requires evaluator version 2".into());
                }
                protection.validate_cancellable(self, cancel)?;
            }
            if stroke.brush.procedural_alpha.is_some() && stroke.evaluator_version != 2 {
                return Err("Procedural brush alphas require evaluator version 2".into());
            }
            if let Some(projector) = &stroke.projector {
                if stroke.evaluator_version != 2 {
                    return Err(
                        "Camera stencil and projection painting require evaluator version 2".into(),
                    );
                }
                projector.validate(self)?;
            }
            if stroke.mode.samples_material() {
                if stroke.evaluator_version != 2 {
                    return Err("Material sampling requires evaluator version 2".into());
                }
                let sampling = stroke
                    .sampling
                    .as_ref()
                    .ok_or("Material sampling requires a prepared source capture")?;
                sampling.settings.validate()?;
                if stroke.mode == PaintMode::Smudge {
                    if matches!(stroke.path, StrokePath::UvPolygon { .. }) {
                        return Err("Smudge needs a brush path, not a filled polygon".into());
                    }
                    if sampling.knots.is_empty() || sampling.knots.len() > 4096 {
                        return Err("Smudge requires 1–4096 captured UV arc knots".into());
                    }
                    let mut previous: Option<[f32; 4]> = None;
                    for knot in &sampling.knots {
                        if knot.iter().any(|v| !v.is_finite())
                            || knot[..2].iter().any(|v| !(-0.00001..=1.00001).contains(v))
                            || knot[2] < 0.
                            || knot[3] < 0.
                            || knot[3] > 4096.
                            || knot[3].fract() != 0.
                        {
                            return Err("Invalid captured smudge knot".into());
                        }
                        if let Some(old) = previous {
                            if knot[3] < old[3]
                                || (knot[3] == old[3] && knot[2] < old[2])
                                || (knot[3] != old[3] && knot[2] != 0.)
                            {
                                return Err(
                                    "Smudge arc knots must stay ordered within their UV runs"
                                        .into(),
                                );
                            }
                        } else if knot[2] != 0. || knot[3] != 0. {
                            return Err("Smudge arc must start at zero".into());
                        }
                        previous = Some(*knot);
                    }
                } else if !sampling.knots.is_empty() {
                    return Err("Only smudge strokes carry UV arc knots".into());
                }
                let capture = sampling
                    .capture
                    .as_ref()
                    .ok_or("Prepare the material source before committing this stroke")?;
                capture.validate(self)?;
                if stroke
                    .brush
                    .channels
                    .keys()
                    .any(|c| !capture.images.contains_key(c))
                {
                    return Err("Captured source is missing a selected brush channel".into());
                }
            } else if stroke.sampling.is_some() {
                return Err(
                    "Sampling configuration requires clone_below, smudge or blur mode".into(),
                );
            }
            if stroke.clone_offset.iter().any(|v| !v.is_finite()) {
                return Err("Clone offset must be finite".into());
            }
            match &stroke.path {
                StrokePath::UvStabilized(_) | StrokePath::SurfaceStabilized(_) => {
                    super::stabilization::validate_resolved_controlled(
                        self, stroke, cancel, counters,
                    )?
                }
                StrokePath::SurfaceBrushFrame(_) => {
                    super::brush_geometry::frame_stamp_count_bound(self, stroke, cancel)?;
                }
                StrokePath::Uv { points } => {
                    if points.is_empty() || points.len() > 100_000 {
                        return Err("Stroke needs 1–100000 points".into());
                    }
                    for point in points {
                        if cancel() {
                            return Err("Stroke preparation cancelled".into());
                        }
                        for v in point {
                            unit(*v, "UV point/pressure")?;
                        }
                    }
                }
                StrokePath::UvPolygon { points } => {
                    validate_polygon(points)?;
                }
                StrokePath::Surface {
                    mesh_hash,
                    points,
                    radius_world,
                }
                | StrokePath::SurfaceBrush(SurfaceBrushPath {
                    mesh_hash,
                    points,
                    radius_world,
                    ..
                }) => {
                    if points.is_empty()
                        || points.len() > 100_000
                        || !radius_world.is_finite()
                        || *radius_world <= 0.
                    {
                        return Err("Surface stroke needs points and a positive radius".into());
                    }
                    for point in points {
                        if cancel() {
                            return Err("Stroke preparation cancelled".into());
                        }
                        unit(point.pressure, "Pressure")?;
                        self.mesh
                            .surface_point(mesh_hash, point.triangle, point.barycentric)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod preparation_capacity_tests {
    use super::*;
    #[test]
    fn prepared_validation_admits_many_identity_sets_and_cleans_up() {
        let mesh = super::super::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "ids",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [16, 16]).unwrap();
        for id in 10..4106 {
            project.selections.push(Selection {
                id,
                name: "part".into(),
                mesh_hash: project.mesh.sha256.clone(),
                triangles: vec![0],
            });
        }
        let budget = super::super::stabilization::control::ScratchBudget::default();
        let held = budget
            .reserve(super::super::stabilization::PREPARATION_BYTES - 1024)
            .unwrap();
        let counters = super::super::stabilization::control::Counters::default();
        let result = project.validate_with_work(5000, &|| false, &counters, &budget);
        assert!(
            result.is_err(),
            "Validation identity sets escaped scratch admission"
        );
        assert_eq!(
            budget.retained_bytes(),
            super::super::stabilization::PREPARATION_BYTES - 1024
        );
        drop(held);
        project
            .validate_with_work(5000, &|| false, &counters, &budget)
            .unwrap();
        assert_eq!(budget.retained_bytes(), 0);
        assert!(
            project
                .validate_with_work(5000, &|| true, &counters, &budget)
                .is_err()
        );
        assert_eq!(budget.retained_bytes(), 0);
    }
}
