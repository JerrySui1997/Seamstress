//! Deterministic, bounded lazy-mouse filtering and authoritative resolved dabs.
use super::{BrushAlignment, BrushSizing, CapturedBrushView, SurfaceBrushReach, SurfaceSample};
use glam::DVec2;
use serde::{Deserialize, Serialize};
pub mod control;
use control::{Counters, ScratchBudget, ScratchPermit, WorkControl};
use std::sync::{Arc, atomic::Ordering};

pub const MAX_INPUTS: usize = 100_000;
pub const MAX_DABS: usize = 100_000;
pub const MAX_OPERATIONS: usize = 1_000_000;
pub const PREPARATION_BYTES: usize = 64 * 1024 * 1024;
const LATTICE: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StabilizationAlgorithm {
    LazyMouseV1,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishPolicy {
    #[default]
    Stop,
    Cursor,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LazyMouseSettings {
    pub algorithm: StabilizationAlgorithm,
    pub distance: f32,
    pub finish: FinishPolicy,
}
impl Default for LazyMouseSettings {
    fn default() -> Self {
        Self {
            algorithm: StabilizationAlgorithm::LazyMouseV1,
            distance: 16.,
            finish: FinishPolicy::Stop,
        }
    }
}
impl LazyMouseSettings {
    pub fn validate(self) -> Result<(), String> {
        if !self.distance.is_finite() || !(0.25..=512.).contains(&self.distance) {
            return Err("Trailing distance must be in 0.25–512".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputPoint {
    pub position: [f32; 2],
    pub pressure: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceLocation {
    Initial { index: u32 },
    Input { segment: u32, fraction: f64 },
    FinishTail { fraction: f64 },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvDab {
    pub point: [f32; 3],
    pub direction: [f32; 2],
    pub source: SourceLocation,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceDab {
    #[serde(deserialize_with = "strict_surface_sample")]
    pub point: SurfaceSample,
    pub pixel: [f32; 2],
    pub direction: [f32; 3],
    pub source: SourceLocation,
    pub component_restart: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StabilizedFootprint {
    Legacy {
        radius_world: f32,
        #[serde(deserialize_with = "super::brush_presets::strict_reach")]
        reach: SurfaceBrushReach,
    },
    Explicit {
        alignment: BrushAlignment,
        sizing: BrushSizing,
        #[serde(deserialize_with = "super::brush_presets::strict_reach")]
        reach: SurfaceBrushReach,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UvStabilizedPath {
    pub settings: LazyMouseSettings,
    #[serde(deserialize_with = "bounded_records")]
    pub input: Vec<InputPoint>,
    #[serde(deserialize_with = "bounded_records")]
    pub dabs: Vec<UvDab>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceStabilizedPath {
    pub settings: LazyMouseSettings,
    pub mesh_hash: String,
    pub view: CapturedBrushView,
    pub footprint: StabilizedFootprint,
    pub spacing_pixels: f32,
    #[serde(deserialize_with = "bounded_records")]
    pub input: Vec<InputPoint>,
    #[serde(deserialize_with = "bounded_records")]
    pub dabs: Vec<SurfaceDab>,
}

/// Filter-space positions use f64 until conversion to authored UV/pixel values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPoint {
    pub position: [f64; 2],
    pub pressure: f32,
    pub source: SourceLocation,
}

/// Constant-size state. Callbacks stream output into the charged preparation.
/// Any callback/validation failure aborts this gesture; discard its state.
#[derive(Clone)]
pub struct LazyMouseState {
    settings: LazyMouseSettings,
    scale: DVec2,
    last: Option<InputPoint>,
    follower: Option<FilterPoint>,
    remaining: f64,
    inputs: usize,
    counters: Arc<Counters>,
    endpoint_pending: bool,
    pressure_pending: bool,
    ended: bool,
}
impl LazyMouseState {
    pub fn new(settings: LazyMouseSettings) -> Result<Self, String> {
        Self::new_scaled(settings, [1., 1.])
    }
    /// UV callers retain raw f32 coordinates and scale them directly in f64.
    pub fn new_scaled(settings: LazyMouseSettings, scale: [f64; 2]) -> Result<Self, String> {
        settings.validate()?;
        if scale.iter().any(|value| !value.is_finite() || *value <= 0.) {
            return Err("Stabilization metric scale must be finite and positive".into());
        }
        Ok(Self {
            settings,
            scale: DVec2::from(scale),
            last: None,
            follower: None,
            remaining: LATTICE,
            inputs: 0,
            counters: Arc::new(Counters::default()),
            endpoint_pending: false,
            pressure_pending: false,
            ended: false,
        })
    }
    fn check(&mut self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        self.counters.work()
    }
    fn advance(&mut self, point: FilterPoint) -> Result<FilterPoint, String> {
        let mut follower = self.follower.unwrap_or(point);
        let delta = DVec2::from(point.position) - DVec2::from(follower.position);
        let length = delta.length();
        if !length.is_finite() {
            return Err("Stabilization metric distance is not representable".into());
        }
        if length > f64::from(self.settings.distance) {
            let next = (DVec2::from(follower.position)
                + delta * ((length - f64::from(self.settings.distance)) / length))
                .to_array();
            // Projecting an endpoint already on the trailing circle can leave
            // an excess of a few rounding units, too small to change either
            // coordinate. Preserve that stationary follower instead of rejecting
            // an ordinary stroke; materially unrepresentable motion still fails.
            let coordinate_scale = point
                .position
                .iter()
                .chain(&follower.position)
                .fold(length, |scale, coordinate| scale.max(coordinate.abs()));
            let roundoff = 8. * f64::EPSILON * coordinate_scale;
            if next.iter().any(|value| !value.is_finite())
                || (next == follower.position
                    && length - f64::from(self.settings.distance) > roundoff)
            {
                return Err("Stabilization follower cannot advance; shorten the stroke".into());
            }
            follower.position = next;
        }
        follower.pressure = point.pressure;
        follower.source = point.source;
        self.follower = Some(follower);
        self.pressure_pending = false;
        Ok(follower)
    }
    pub fn push(
        &mut self,
        point: InputPoint,
        cancel: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(FilterPoint) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.ended {
            return Err("Cannot append input after End".into());
        }
        if point.position.iter().any(|v| !v.is_finite())
            || !point.pressure.is_finite()
            || !(0. ..=1.).contains(&point.pressure)
        {
            return Err("Stabilization input needs finite positions and pressure in 0–1".into());
        }
        if self.inputs >= MAX_INPUTS {
            return Err("Stabilization raw input limit reached; shorten the stroke".into());
        }
        let scaled_position = DVec2::from(point.position.map(f64::from)) * self.scale;
        if !scaled_position.is_finite() {
            return Err("Stabilization metric position is not representable".into());
        }
        self.check(cancel)?;
        let index = self.inputs;
        self.inputs += 1;
        let previous = self.last.replace(point);
        let Some(previous) = previous else {
            let first = FilterPoint {
                position: scaled_position.to_array(),
                pressure: point.pressure,
                source: SourceLocation::Initial { index: 0 },
            };
            self.follower = Some(first);
            return emit(first);
        };
        let start =
            DVec2::from((DVec2::from(previous.position.map(f64::from)) * self.scale).to_array());
        let delta =
            DVec2::from((DVec2::from(point.position.map(f64::from)) * self.scale).to_array())
                - start;
        let length = delta.length();
        if !length.is_finite() {
            return Err("Stabilization metric distance is not representable".into());
        }
        if length == 0. {
            if let Some(follower) = &mut self.follower {
                follower.pressure = point.pressure;
                self.pressure_pending = true;
            }
            return Ok(());
        }
        let mut distance = self.remaining;
        let mut last_distance = None;
        let mut previous_lattice = start.to_array();
        while distance <= length {
            self.check(cancel)?;
            let fraction = distance / length;
            let sample = FilterPoint {
                position: (start + delta * fraction).to_array(),
                pressure: interpolate_pressure(previous.pressure, point.pressure, fraction),
                source: SourceLocation::Input {
                    segment: (index - 1) as u32,
                    fraction,
                },
            };
            if sample.position == previous_lattice {
                return Err(
                    "Stabilization lattice position cannot advance; shorten the stroke".into(),
                );
            }
            previous_lattice = sample.position;
            let filtered = self.advance(sample)?;
            emit(filtered)?;
            last_distance = Some(distance);
            let next = distance + LATTICE;
            if !next.is_finite() || next <= distance {
                return Err("Stabilization lattice cannot advance; shorten the stroke".into());
            }
            distance = next;
        }
        self.remaining = match last_distance {
            Some(last) => LATTICE - (length - last),
            None => self.remaining - length,
        };
        if !self.remaining.is_finite() || self.remaining <= 0. || self.remaining > LATTICE {
            return Err("Stabilization lattice lost precision; shorten the stroke".into());
        }
        self.endpoint_pending = last_distance != Some(length);
        Ok(())
    }
    /// Querying a tether neither commits an input endpoint nor consumes phase.
    pub fn preview(&self) -> Option<FilterPoint> {
        let mut state = self.clone();
        let last = state.last?;
        state
            .advance(FilterPoint {
                position: (DVec2::from(last.position.map(f64::from)) * self.scale).to_array(),
                pressure: last.pressure,
                source: if state.inputs > 1 {
                    SourceLocation::Input {
                        segment: (state.inputs - 2) as u32,
                        fraction: 1.,
                    }
                } else {
                    SourceLocation::Initial { index: 0 }
                },
            })
            .ok()
    }
    pub fn end(
        &mut self,
        cancel: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(FilterPoint) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.ended {
            return Err("Stabilization End was already supplied".into());
        }
        self.check(cancel)?;
        let last = self.last.ok_or("Stabilization needs at least one input")?;
        self.ended = true;
        if self.endpoint_pending {
            let filtered = self.advance(FilterPoint {
                position: (DVec2::from(last.position.map(f64::from)) * self.scale).to_array(),
                pressure: last.pressure,
                source: SourceLocation::Input {
                    segment: (self.inputs - 2) as u32,
                    fraction: 1.,
                },
            })?;
            emit(filtered)?;
        }
        if self.pressure_pending {
            if let Some(follower) = self.follower {
                emit(follower)?;
            }
            self.pressure_pending = false;
        }
        if self.settings.finish == FinishPolicy::Cursor {
            let tail = FilterPoint {
                position: (DVec2::from(last.position.map(f64::from)) * self.scale).to_array(),
                pressure: last.pressure,
                source: SourceLocation::FinishTail { fraction: 1. },
            };
            if self
                .follower
                .is_some_and(|follower| follower.position != tail.position)
            {
                emit(tail)?;
                self.follower = Some(tail);
            }
        }
        Ok(())
    }
}

/// Per-layer transient intent. Off serialization is owned by BrushToolSettings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StabilizationIntent {
    pub enabled: bool,
    pub uv_distance: f32,
    pub screen_distance: f32,
    pub finish: FinishPolicy,
}
impl Default for StabilizationIntent {
    fn default() -> Self {
        Self {
            enabled: false,
            uv_distance: 16.,
            screen_distance: 16.,
            finish: FinishPolicy::Stop,
        }
    }
}
impl StabilizationIntent {
    pub fn validate(self) -> Result<(), String> {
        for distance in [self.uv_distance, self.screen_distance] {
            LazyMouseSettings {
                distance,
                finish: self.finish,
                ..Default::default()
            }
            .validate()?;
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortableStabilization {
    algorithm: StabilizationAlgorithm,
    uv_distance: f32,
    screen_distance: f32,
    finish: FinishPolicy,
}
impl From<StabilizationIntent> for PortableStabilization {
    fn from(value: StabilizationIntent) -> Self {
        Self {
            algorithm: StabilizationAlgorithm::LazyMouseV1,
            uv_distance: value.uv_distance,
            screen_distance: value.screen_distance,
            finish: value.finish,
        }
    }
}
impl From<PortableStabilization> for StabilizationIntent {
    fn from(value: PortableStabilization) -> Self {
        Self {
            enabled: true,
            uv_distance: value.uv_distance,
            screen_distance: value.screen_distance,
            finish: value.finish,
        }
    }
}

// Convex weights preserve tiny positive endpoints, including f32 subnormals.
fn interpolate_pressure(start: f32, end: f32, fraction: f64) -> f32 {
    if fraction == 0. {
        return start;
    }
    if fraction == 1. {
        return end;
    }
    (f64::from(start) * (1. - fraction) + f64::from(end) * fraction) as f32
}

struct DabResampler<'a> {
    spacing: f64,
    remaining: f64,
    last: Option<FilterPoint>,
    dabs: Vec<UvDab>,
    dab_permit: ScratchPermit,
    scale: DVec2,
    source_arcs: &'a [f64],
    counters: Arc<Counters>,
}
impl DabResampler<'_> {
    fn source_arc(&self, source: SourceLocation) -> f64 {
        match source {
            SourceLocation::Initial { index } => self.source_arcs[index as usize],
            SourceLocation::Input { segment, fraction } => {
                let index = segment as usize;
                self.source_arcs[index]
                    + (self.source_arcs[index + 1] - self.source_arcs[index]) * fraction
            }
            SourceLocation::FinishTail { .. } => *self.source_arcs.last().unwrap_or(&0.),
        }
    }
    fn interpolate_source(
        &self,
        a: SourceLocation,
        b: SourceLocation,
        fraction: f64,
    ) -> SourceLocation {
        if let SourceLocation::FinishTail { fraction: end } = b {
            let start = match a {
                SourceLocation::FinishTail { fraction } => fraction,
                _ => 0.,
            };
            return SourceLocation::FinishTail {
                fraction: start + (end - start) * fraction,
            };
        }
        let start = self.source_arc(a);
        let end = self.source_arc(b);
        let distance = start + (end - start) * fraction;
        let segment = self
            .source_arcs
            .partition_point(|arc| *arc <= distance)
            .saturating_sub(1)
            .min(self.source_arcs.len().saturating_sub(2));
        if self.source_arcs.len() == 1 {
            return SourceLocation::Initial { index: 0 };
        }
        let length = self.source_arcs[segment + 1] - self.source_arcs[segment];
        SourceLocation::Input {
            segment: segment as u32,
            fraction: if length == 0. {
                1.
            } else {
                (distance - self.source_arcs[segment]) / length
            },
        }
    }
    fn append(&mut self, point: FilterPoint, direction: DVec2) -> Result<(), String> {
        self.counters.work()?;
        if self.dabs.len() >= MAX_DABS {
            return Err(
                "Stabilized dab limit reached; shorten input or increase brush spacing".into(),
            );
        }
        self.dab_permit.reserve_vec(&mut self.dabs, MAX_DABS)?;
        let uv = DVec2::from(point.position) / self.scale;
        let direction = direction / self.scale;
        if !uv.is_finite() || !direction.is_finite() {
            return Err("Stabilized dab is not representable".into());
        }
        self.dabs.push(UvDab {
            point: [uv.x as f32, uv.y as f32, point.pressure],
            direction: [direction.x as f32, direction.y as f32],
            source: point.source,
        });
        Ok(())
    }
    fn push(&mut self, point: FilterPoint, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        self.counters.work()?;
        let Some(previous) = self.last.replace(point) else {
            return self.append(point, DVec2::ZERO);
        };
        let start = DVec2::from(previous.position);
        let delta = DVec2::from(point.position) - start;
        let length = delta.length();
        if length == 0. {
            return Ok(());
        }
        let direction = delta / length;
        if self.dabs.len() == 1 && self.dabs[0].direction == [0., 0.] {
            self.dabs[0].direction = (direction / self.scale).to_array().map(|v| v as f32);
        }
        let mut distance = self.remaining;
        let mut last_distance = None;
        while distance <= length {
            if cancel() {
                return Err("Stroke preparation cancelled".into());
            }
            let fraction = distance / length;
            self.append(
                FilterPoint {
                    position: (start + delta * fraction).to_array(),
                    pressure: interpolate_pressure(previous.pressure, point.pressure, fraction),
                    source: self.interpolate_source(previous.source, point.source, fraction),
                },
                direction,
            )?;
            last_distance = Some(distance);
            let next = distance + self.spacing;
            if !next.is_finite() || next <= distance {
                return Err("Stabilized dab spacing cannot advance; increase spacing".into());
            }
            distance = next;
        }
        self.remaining = match last_distance {
            Some(last) => self.spacing - (length - last),
            None => self.remaining - length,
        };
        if !self.remaining.is_finite() || self.remaining <= 0. || self.remaining > self.spacing {
            return Err("Stabilized dab spacing lost precision; increase spacing".into());
        }
        Ok(())
    }
}

/// Worker-side UV authoring. Saved dabs are the replay authority.
pub fn prepare_uv(
    settings: LazyMouseSettings,
    input: Vec<InputPoint>,
    reference: [u32; 2],
    brush: &super::Brush,
    cancel: &dyn Fn() -> bool,
) -> Result<UvStabilizedPath, String> {
    let mut control = WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default()));
    prepare_uv_controlled(settings, input, reference, brush, cancel, &mut control)
}
pub(crate) fn prepare_uv_controlled(
    settings: LazyMouseSettings,
    input: Vec<InputPoint>,
    reference: [u32; 2],
    brush: &super::Brush,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<UvStabilizedPath, String> {
    settings.validate()?;
    control.charge_input(
        input
            .capacity()
            .checked_mul(std::mem::size_of::<InputPoint>())
            .ok_or("Preparation size overflow")?,
    )?;
    control
        .counters
        .input_records
        .store(input.len(), Ordering::Relaxed);
    super::validate_resolution(reference)?;
    super::validate_brush(brush)?;
    if input.is_empty() || input.len() > MAX_INPUTS {
        return Err("Stabilization needs 1–100000 raw inputs".into());
    }
    let scale = DVec2::new(reference[0] as f64, reference[1] as f64);
    let mut source_permit = control
        .scratch
        .reserve(input.len() * std::mem::size_of::<f64>())?;
    let mut source_arcs = Vec::new();
    source_arcs
        .try_reserve_exact(input.len())
        .map_err(|_| "Stabilization source allocation failed")?;
    source_permit.resize(source_arcs.capacity() * std::mem::size_of::<f64>())?;
    source_arcs.push(0.);
    for (index, point) in input.iter().enumerate() {
        control.counters.work()?;
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        if point
            .position
            .iter()
            .any(|value| !value.is_finite() || !(0. ..=1.).contains(value))
        {
            return Err("UV stabilization input must be in 0–1".into());
        }
        if index > 0 {
            let previous = DVec2::from(input[index - 1].position.map(f64::from)) * scale;
            let current = DVec2::from(point.position.map(f64::from)) * scale;
            source_arcs.push(source_arcs[index - 1] + (current - previous).length());
        }
    }
    let spacing = f64::from(brush.radius) * f64::from(brush.spacing);
    let mut sampler = DabResampler {
        spacing,
        remaining: spacing,
        last: None,
        dabs: Vec::new(),
        dab_permit: control.scratch.reserve(0)?,
        scale,
        source_arcs: &source_arcs,
        counters: control.counters.clone(),
    };
    let mut filter = LazyMouseState::new_scaled(settings, scale.to_array())?;
    filter.counters = control.counters.clone();
    for &point in &input {
        filter.push(point, cancel, &mut |point| sampler.push(point, cancel))?;
    }
    filter.end(cancel, &mut |point| sampler.push(point, cancel))?;
    if settings.finish == FinishPolicy::Cursor {
        let end = filter
            .follower
            .ok_or("Stabilization produced no follower")?;
        let end_uv = (DVec2::from(end.position) / scale)
            .to_array()
            .map(|v| v as f32);
        if sampler
            .dabs
            .last()
            .is_none_or(|last| [last.point[0], last.point[1]] != end_uv)
        {
            let direction = sampler.dabs.last().map_or(DVec2::ZERO, |last| {
                DVec2::from(last.direction.map(f64::from)) * scale
            });
            sampler.append(end, direction)?;
        }
    }
    control
        .counters
        .input_records
        .store(input.len(), Ordering::Relaxed);
    control.retain(sampler.dab_permit);
    Ok(UvStabilizedPath {
        settings,
        input,
        dabs: sampler.dabs,
    })
}

/// Raw authoring intent, before first-hit frame capture and dab resolution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StabilizedFootprintIntent {
    Legacy {
        radius_world: f32,
        #[serde(deserialize_with = "super::brush_presets::strict_reach")]
        reach: SurfaceBrushReach,
    },
    Explicit {
        alignment: super::brush_presets::BrushAlignmentMode,
        sizing: BrushSizing,
        #[serde(deserialize_with = "super::brush_presets::strict_reach")]
        reach: SurfaceBrushReach,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "space", rename_all = "snake_case", deny_unknown_fields)]
pub enum RawStrokeInput {
    Uv {
        #[serde(deserialize_with = "bounded_records")]
        points: Vec<InputPoint>,
    },
    Screen {
        #[serde(deserialize_with = "bounded_records")]
        points: Vec<InputPoint>,
        mesh_hash: String,
        view: CapturedBrushView,
        footprint: StabilizedFootprintIntent,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilizedStrokeRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<super::protection::StrokeProtection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub particles: Option<super::particles::ParticleStroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<super::sampling::StrokeSampling>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projector: Option<super::projector::StrokeProjector>,
    pub reference_resolution: [u32; 2],
    pub mode: super::PaintMode,
    #[serde(deserialize_with = "super::brush_presets::strict_brush")]
    pub brush: super::Brush,
    pub clone_offset: [f32; 2],
    pub settings: LazyMouseSettings,
    pub input: RawStrokeInput,
}
pub mod preview;

fn validate_provenance(source: SourceLocation, count: usize) -> Result<(), String> {
    let valid = match source {
        SourceLocation::Initial { index } => (index as usize) < count,
        SourceLocation::Input { segment, fraction } => {
            (segment as usize)
                .checked_add(1)
                .is_some_and(|next| next < count)
                && fraction.is_finite()
                && (0. ..=1.).contains(&fraction)
        }
        SourceLocation::FinishTail { fraction } => {
            fraction.is_finite() && (0. ..=1.).contains(&fraction)
        }
    };
    if valid {
        Ok(())
    } else {
        Err("Resolved dab source location is outside captured input".into())
    }
}
pub fn validate_resolved(
    project: &super::AssetProject,
    stroke: &super::Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    validate_resolved_controlled(project, stroke, cancel, &Counters::default())
}
pub(crate) fn validate_resolved_controlled(
    project: &super::AssetProject,
    stroke: &super::Stroke,
    cancel: &dyn Fn() -> bool,
    counters: &Counters,
) -> Result<(), String> {
    if stroke.evaluator_version != 2 {
        return Err("Stabilized paths require evaluator version 2".into());
    }
    let (settings, input, count) = match &stroke.path {
        super::StrokePath::UvStabilized(path) => (path.settings, &path.input, path.dabs.len()),
        super::StrokePath::SurfaceStabilized(path) => (path.settings, &path.input, path.dabs.len()),
        _ => return Err("Resolved stabilization path required".into()),
    };
    settings.validate()?;
    if input.is_empty()
        || input.len() > MAX_INPUTS
        || count == 0
        || count > MAX_DABS
        || input.len() + count > 200_000
    {
        return Err("Stabilized path exceeds raw/dab record limits".into());
    }
    for point in input {
        counters.work()?;
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        if matches!(stroke.path, super::StrokePath::UvStabilized(_))
            && point.position.iter().any(|v| !(0. ..=1.).contains(v))
        {
            return Err("UV stabilization input must be in 0–1".into());
        }
        if point.position.iter().any(|v| !v.is_finite())
            || !point.pressure.is_finite()
            || !(0. ..=1.).contains(&point.pressure)
        {
            return Err("Invalid stabilized source position or pressure".into());
        }
    }
    match &stroke.path {
        super::StrokePath::UvStabilized(path) => {
            for dab in &path.dabs {
                counters.work()?;
                if cancel() {
                    return Err("Stroke preparation cancelled".into());
                }
                validate_provenance(dab.source, input.len())?;
                if dab
                    .point
                    .iter()
                    .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
                    || dab.direction.iter().any(|v| !v.is_finite())
                {
                    return Err("Invalid resolved UV dab".into());
                }
                counters.validated_dabs.fetch_add(1, Ordering::Relaxed);
            }
        }
        super::StrokePath::SurfaceStabilized(path) => {
            for dab in &path.dabs {
                counters.work()?;
                if cancel() {
                    return Err("Stroke preparation cancelled".into());
                }
                validate_provenance(dab.source, input.len())?;
                if dab.pixel.iter().any(|v| !v.is_finite())
                    || dab.direction.iter().any(|v| !v.is_finite())
                {
                    return Err("Invalid resolved surface pixel or direction".into());
                }
                counters.validated_dabs.fetch_add(1, Ordering::Relaxed);
            }
            let spacing = super::brush_geometry::stabilized_spacing_pixels(project, stroke)?;
            if spacing.to_bits() != path.spacing_pixels.to_bits() {
                return Err(
                    "Saved projected spacing differs from the first resolved footprint".into(),
                );
            }
            super::brush_geometry::plan_stabilized_stroke_controlled(
                project, stroke, cancel, counters,
            )?;
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn strict_surface_sample<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<SurfaceSample, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Required {
        triangle: u32,
        barycentric: [f32; 3],
        pressure: f32,
    }
    let point = Required::deserialize(deserializer)?;
    Ok(SurfaceSample {
        triangle: point.triangle,
        barycentric: point.barycentric,
        pressure: point.pressure,
    })
}
pub mod screen;

/// Reject an oversized new-tag array before allocating its unsupported tail.
fn bounded_records<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    struct Records<T>(std::marker::PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for Records<T> {
        type Value = Vec<T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("at most 100000 stabilization records")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Vec<T>, A::Error> {
            use serde::de::Error;
            if sequence.size_hint().is_some_and(|count| count > MAX_INPUTS) {
                return Err(A::Error::custom("Stabilization record limit exceeded"));
            }
            let mut values = Vec::new();
            if let Some(count) = sequence.size_hint() {
                values.try_reserve_exact(count).map_err(A::Error::custom)?;
            }
            while let Some(value) = sequence.next_element()? {
                if values.len() == MAX_INPUTS {
                    return Err(A::Error::custom("Stabilization record limit exceeded"));
                }
                if values.len() == values.capacity() {
                    let capacity = values.capacity().max(16).saturating_mul(2).min(MAX_INPUTS);
                    values
                        .try_reserve_exact(capacity - values.len())
                        .map_err(A::Error::custom)?;
                }
                values.push(value);
            }
            Ok(values)
        }
    }
    deserializer.deserialize_seq(Records(std::marker::PhantomData))
}
