//! Representative-patch geometry. Canonical heights are source texels.
use super::{PatternGraph, RegionRole, graph, relief};
use crate::pixels::Pixels;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const BINS: usize = 33;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfacePrototype {
    pub control: [[f32; 4]; 4],
    pub depth_gain: f32,
    pub edge_width: f32,
    pub thickness: f32,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceSettings {
    pub representative_id: Option<u32>,
    pub prototype: Option<SurfacePrototype>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceSummary {
    pub representative_id: u32,
    pub confidence: f32,
    pub automatic: SurfacePrototype,
    pub evidence: Vec<String>,
}

pub fn validate_settings(settings: &SurfaceSettings) -> Result<(), String> {
    if settings.representative_id == Some(0) {
        return Err("Representative must name a nonzero structural piece".into());
    }
    if let Some(p) = &settings.prototype {
        validate_prototype(p)?;
    }
    Ok(())
}
impl Default for SurfacePrototype {
    fn default() -> Self {
        Self {
            control: [[0.; 4]; 4],
            depth_gain: 1.,
            edge_width: 0.04,
            thickness: 0.02,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Chart {
    axis: [f32; 2],
    across: [f32; 2],
    // Axis and transverse extrema at pixel centres; width includes pixel footprint.
    bounds: [f32; 4],
    start: Vec<f32>,
    end: Vec<f32>,
    side_start: Vec<f32>,
    side_end: Vec<f32>,
    clipped: bool,
    area: usize,
    rim_crown: f32,
    rim_fit: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurfaceInstance {
    pub id: u32,
    pub confidence: f32,
    chart: Chart,
}
impl SurfaceInstance {
    /// Source-pixel location for across `u`, along `v` chart coordinates.
    pub fn position(&self, u: f32, v: f32) -> [f32; 2] {
        let c = &self.chart;
        let u = u.clamp(0., 1.);
        let v = v.clamp(0., 1.);
        let length = (c.bounds[1] - c.bounds[0]).max(1.);
        let width = (c.bounds[3] - c.bounds[2]).max(1.);
        let mut s = c.bounds[0] + length * v;
        let mut t = c.bounds[2] + width * u;
        // Invert the coupled end/side contour warp by fixed-point iteration.
        // At a clipped end only visible contour coordinates are available.
        for _ in 0..16 {
            let f = ((s - c.bounds[0]) / length).clamp(0., 1.);
            let l = lerp_bins(&c.side_start, f);
            let r = lerp_bins(&c.side_end, f);
            t = l + (r - l) * u;
            let f = ((t - c.bounds[2]) / width).clamp(0., 1.);
            let a = lerp_bins(&c.start, f);
            let b = lerp_bins(&c.end, f);
            s = a + (b - a) * v;
        }
        [
            s * c.axis[0] + t * c.across[0],
            s * c.axis[1] + t * c.across[1],
        ]
    }
    pub fn width_texels(&self) -> f32 {
        self.chart.bounds[3] - self.chart.bounds[2] + 1.
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurfaceProposal {
    pub prototype: SurfacePrototype,
    pub instances: Vec<SurfaceInstance>,
    pub representative_id: u32,
    pub confidence: f32,
    pub evidence: Vec<String>,
    dimensions: [usize; 2],
    // Guard against applying serialized charts to a different partition.
    label_signature: u64,
}
#[derive(Clone, Debug)]
pub struct SurfaceResult {
    pub height: Pixels,
    pub normal: Pixels,
    pub confidence: Pixels,
    pub notes: Vec<String>,
}
/// Bicubic Bezier height, with rows along and columns across the shared frame.
/// This omits edge taper and thickness; those are applied in source texels.
pub fn evaluate_patch(p: &SurfacePrototype, u: f32, v: f32) -> f32 {
    let bernstein = |x: f32| {
        let x = x.clamp(0., 1.);
        let q = 1. - x;
        [q * q * q, 3. * x * q * q, 3. * x * x * q, x * x * x]
    };
    let a = bernstein(v);
    let b = bernstein(u);
    let mut h = 0.;
    for (i, row) in p.control.iter().enumerate() {
        for (j, z) in row.iter().enumerate() {
            h += a[i] * b[j] * z;
        }
    }
    h * p.depth_gain
}
fn cancelled(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Surface generation cancelled".into())
    } else {
        Ok(())
    }
}
fn dot(p: [f32; 2], a: [f32; 2]) -> f32 {
    p[0] * a[0] + p[1] * a[1]
}
fn canonical(mut a: [f32; 2]) -> [f32; 2] {
    let k = if a[0].abs() > a[1].abs() { 0 } else { 1 };
    if a[k] < 0. {
        a[0] = -a[0];
        a[1] = -a[1];
    }
    a
}
fn signature(g: &PatternGraph) -> u64 {
    g.labels.iter().fold(0xcbf29ce484222325u64, |s, id| {
        (s ^ *id as u64).wrapping_mul(0x100000001b3)
    })
}
fn validate_surface_overlaps(g: &PatternGraph, structural: &BTreeSet<u32>) -> Result<(), String> {
    if g.overlaps
        .iter()
        .any(|o| !structural.contains(&o.upper) || !structural.contains(&o.lower))
    {
        return Err("Surface overlap constraints require structural upper and lower IDs; Appearance and Unknown geometry is unmodelled".into());
    }
    Ok(())
}
fn lerp_bins(values: &[f32], v: f32) -> f32 {
    let x = v.clamp(0., 1.) * (BINS - 1) as f32;
    let i = (x.floor() as usize).min(BINS - 2);
    let t = x - i as f32;
    // C1 cubic interpolation avoids slopes jumping at chart-bin boundaries.
    let a = values[i.saturating_sub(1)];
    let b = values[i];
    let c = values[i + 1];
    let d = values[(i + 2).min(BINS - 1)];
    0.5 * ((2. * b)
        + (-a + c) * t
        + (2. * a - 5. * b + 4. * c - d) * t * t
        + (-a + 3. * b - 3. * c + d) * t * t * t)
}
fn regularize_bins(values: &mut [f32]) {
    // Bounded low-pass contour regularization; this changes the chart, never
    // accepted labels or output normals. Detail below a few texels is not
    // credible body geometry in this deliberately small control patch.
    for _ in 0..3 {
        let before = values.to_vec();
        for (i, value) in values.iter_mut().enumerate() {
            *value = (before[i.saturating_sub(2)]
                + 4. * before[i.saturating_sub(1)]
                + 6. * before[i]
                + 4. * before[(i + 1).min(BINS - 1)]
                + before[(i + 2).min(BINS - 1)])
                / 16.;
        }
    }
}
fn straight_side_support(c: &Chart) -> bool {
    // Rounded closed silhouettes narrow at both axis ends. They must not be
    // treated as visible swept rims merely because a parabola fits an arc.
    let span = |f| lerp_bins(&c.side_end, f) - lerp_bins(&c.side_start, f);
    let middle = span(0.5).max(1.);
    span(0.2).min(span(0.8)) / middle > 0.92
}
fn fill_bins(values: &mut [f32], fallback: f32) {
    let good: Vec<_> = values
        .iter()
        .enumerate()
        .filter_map(|(i, x)| x.is_finite().then_some((i, *x)))
        .collect();
    for (i, x) in values.iter_mut().enumerate() {
        if x.is_finite() {
            continue;
        }
        let before = good.iter().rev().find(|(k, _)| *k < i);
        let after = good.iter().find(|(k, _)| *k > i);
        *x = match (before, after) {
            (Some((a, va)), Some((b, vb))) => va + (vb - va) * (i - a) as f32 / (b - a) as f32,
            (Some((_, v)), _) | (_, Some((_, v))) => *v,
            _ => fallback,
        };
    }
}
// Least-squares quadratic end-contour fit: a + b*v + c*4*v*(1-v).
// c is an image-space sag, not a recovered physical depth.
fn rim_fit(values: &[f32], width: f32) -> (f32, f32) {
    let mut m = [[0f64; 4]; 3];
    for (i, z) in values.iter().enumerate().take(BINS - 3).skip(3) {
        let v = i as f64 / (BINS - 1) as f64;
        let b = [1., v, 4. * v * (1. - v)];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += b[r] * b[c];
            }
            m[r][3] += b[r] * (*z as f64);
        }
    }
    for k in 0..3 {
        let d = m[k][k];
        if d.abs() < 1e-10 {
            return (0., 0.);
        }
        for j in k..4 {
            m[k][j] /= d;
        }
        for i in 0..3 {
            if i != k {
                let d = m[i][k];
                for j in k..4 {
                    m[i][j] -= d * m[k][j];
                }
            }
        }
    }
    let [a, b, c] = [m[0][3], m[1][3], m[2][3]];
    let mut residual = 0.;
    for (i, z) in values.iter().enumerate().take(BINS - 3).skip(3) {
        let v = i as f64 / (BINS - 1) as f64;
        residual += (*z as f64 - a - b * v - c * 4. * v * (1. - v)).powi(2);
    }
    let rms = (residual / (BINS - 6) as f64).sqrt() as f32;
    let crown = c.abs() as f32 / width;
    let fit = (1. - rms / (c.abs() as f32 * 0.3 + 0.5)).clamp(0., 1.);
    if crown < 0.018 || crown > 0.35 || fit < 0.45 {
        (0., fit)
    } else {
        (crown, fit)
    }
}
fn chart(points: &[[f32; 2]], axis: [f32; 2], across: [f32; 2], g: &PatternGraph) -> Chart {
    let mut bounds = [
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    let mut clipped = false;
    for &p in points {
        let s = dot(p, axis);
        let t = dot(p, across);
        bounds[0] = bounds[0].min(s);
        bounds[1] = bounds[1].max(s);
        bounds[2] = bounds[2].min(t);
        bounds[3] = bounds[3].max(t);
        clipped |= p[0] == 0.
            || p[1] == 0.
            || p[0] == (g.width - 1) as f32
            || p[1] == (g.height - 1) as f32;
    }
    let mut start = vec![f32::INFINITY; BINS];
    let mut end = vec![f32::NEG_INFINITY; BINS];
    let mut side_start = start.clone();
    let mut side_end = end.clone();
    let length = (bounds[1] - bounds[0]).max(1.);
    let width = (bounds[3] - bounds[2]).max(1.);
    for &p in points {
        let s = dot(p, axis);
        let t = dot(p, across);
        let v = (((t - bounds[2]) / width * (BINS - 1) as f32).round() as usize).min(BINS - 1);
        let u = (((s - bounds[0]) / length * (BINS - 1) as f32).round() as usize).min(BINS - 1);
        start[v] = start[v].min(s);
        end[v] = end[v].max(s);
        side_start[u] = side_start[u].min(t);
        side_end[u] = side_end[u].max(t);
    }
    fill_bins(&mut start, bounds[0]);
    fill_bins(&mut end, bounds[1]);
    fill_bins(&mut side_start, bounds[2]);
    fill_bins(&mut side_end, bounds[3]);
    let a = rim_fit(&start, width + 1.);
    let b = rim_fit(&end, width + 1.);
    let (rim_crown, rim_fit) = if a.0 * a.1 > b.0 * b.1 { a } else { b };
    regularize_bins(&mut start);
    regularize_bins(&mut end);
    regularize_bins(&mut side_start);
    regularize_bins(&mut side_end);
    Chart {
        axis,
        across,
        bounds,
        start,
        end,
        side_start,
        side_end,
        clipped,
        area: points.len(),
        rim_crown,
        rim_fit,
    }
}
/// Propose from supplied structural contours. Source intensity is deliberately
/// unused: segmentation provenance belongs to the graph, not shape-from-paint.
pub fn propose(
    source: &Pixels,
    g: &PatternGraph,
    representative: Option<u32>,
    cancel: &dyn Fn() -> bool,
) -> Result<SurfaceProposal, String> {
    cancelled(cancel)?;
    relief::validate_image(source, None)?;
    graph::validate(g)?;
    relief::validate_graph(source, g)?;
    let structural: BTreeSet<_> = g
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Structural)
        .map(|r| r.id)
        .collect();
    validate_surface_overlaps(g, &structural)?;
    let mut points: BTreeMap<u32, Vec<[f32; 2]>> =
        structural.iter().map(|id| (*id, vec![])).collect();
    for y in 0..g.height {
        cancelled(cancel)?;
        for x in 0..g.width {
            if let Some(p) = points.get_mut(&g.labels[y * g.width + x]) {
                p.push([x as f32, y as f32]);
            }
        }
    }
    if points.is_empty() {
        return Err("No structural pieces; Appearance and Unknown regions are excluded from surface fitting".into());
    }
    // One axis for the entire proposal: reliable graph contour-flow evidence
    // takes precedence. Fallback pools centred covariance, never per-ID axes.
    let (axis, axis_note) = if g.evidence.confidence >= 0.35 {
        (
            canonical([g.evidence.orientation.cos(), g.evidence.orientation.sin()]),
            "Shared axis uses graph contour-flow orientation; its sign is an editable image-coordinate convention",
        )
    } else {
        let mut cov = [0f64; 3];
        for p in points.values() {
            let n = p.len() as f64;
            let cx = p.iter().map(|p| p[0] as f64).sum::<f64>() / n;
            let cy = p.iter().map(|p| p[1] as f64).sum::<f64>() / n;
            for p in p {
                let x = p[0] as f64 - cx;
                let y = p[1] as f64 - cy;
                cov[0] += x * x / n;
                cov[1] += x * y / n;
                cov[2] += y * y / n;
            }
        }
        let angle = (0.5 * (2. * cov[1]).atan2(cov[0] - cov[2])) as f32;
        (
            canonical([angle.cos(), angle.sin()]),
            "Shared axis is a low-confidence pooled-contour covariance fallback; no per-mask aspect-axis flipping",
        )
    };
    let across = canonical([-axis[1], axis[0]]);
    let mut instances: Vec<_> = points
        .iter()
        .map(|(id, p)| SurfaceInstance {
            id: *id,
            confidence: 0.25,
            chart: chart(p, axis, across, g),
        })
        .collect();
    let chosen = if let Some(id) = representative {
        instances
            .iter()
            .position(|i| i.id == id)
            .ok_or("Representative must name a structural piece")?
    } else {
        instances
            .iter()
            .enumerate()
            .max_by_key(|(_, i)| (!i.chart.clipped, i.chart.area, std::cmp::Reverse(i.id)))
            .map(|(k, _)| k)
            .unwrap()
    };
    let representative_id = instances[chosen].id;
    let rep = &instances[chosen].chart;
    let rep_width = rep.bounds[3] - rep.bounds[2] + 1.;
    let rep_length = rep.bounds[1] - rep.bounds[0] + 1.;
    // Repeated end arcs support a swept crown even for near-square pieces.
    // A round closed silhouette does not distinguish an inflated 3D surface.
    let ratio = rep_length / rep_width;
    let mut measured: Vec<(f32, f32)> = instances
        .iter()
        .filter_map(|i| {
            let c = &i.chart;
            let r = (c.bounds[1] - c.bounds[0] + 1.) / (c.bounds[3] - c.bounds[2] + 1.);
            (!c.clipped
                && straight_side_support(c)
                && c.rim_crown > 0.
                && c.rim_fit > 0.55
                && (r / ratio - 1.).abs() < 0.5)
                .then_some((c.rim_crown, c.rim_fit))
        })
        .collect();
    // Only relatively straight-side repeats support an end-rim observation.
    // A warped representative can still use observations from its repeats.
    measured.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut prototype = SurfacePrototype::default();
    let mut evidence = vec![
        axis_note.into(),
        format!(
            "Structural contours fitted for {} IDs; source brightness/colour never enters the surface fit",
            instances.len()
        ),
        "Appearance and Unknown IDs are excluded; unlabelled pixels remain at zero height".into(),
    ];
    evidence.extend(
        g.evidence
            .notes
            .iter()
            .map(|n| format!("Layout provenance: {n}")),
    );
    let confidence;
    if !measured.is_empty() {
        let crown = measured[measured.len() / 2].0;
        for (i, row) in prototype.control.iter_mut().enumerate() {
            let slope = 0.035 * i as f32 / 3.;
            *row = [
                slope,
                slope + 4. * crown / 3.,
                slope + 4. * crown / 3.,
                slope,
            ];
        }
        confidence = (0.45
            + measured.iter().map(|v| v.1).sum::<f32>() / measured.len() as f32 * 0.25)
            .min(0.7);
        evidence.push(format!("Measured quadratic end-contour sag / transverse width = {crown:.4}, pooled median of {} unclipped compatible contours; this initializes a nonlinear Bezier crown",measured.len()));
        evidence.push("Contour projection cannot prove convexity or absolute depth; using positive sag as crown and unit projection-to-depth gain is a shape prior".into());
    } else {
        // Tensor product of two quadratic domes; body curvature exists away
        // from seams. It remains an explicitly unsupported inflation prior.
        for i in 1..3 {
            for j in 1..3 {
                prototype.control[i][j] = 0.12 * 16. / 9.;
            }
        }
        confidence = 0.2;
        evidence.push("No decisive repeated rim curvature: low-confidence inflated-patch shape prior, not image-recovered convexity, stone or emboss recognition".into());
    }
    evidence.push("Depth gain, 0.02-width thickness, 0.04-width edge taper and rim-supported +axis longitudinal rise 0.035 are editable priors; image-coordinate sign is not inferred overlap direction".into());
    evidence.push("Contour charts use three five-tap low-pass passes and continuous-derivative cubic interpolation to suppress raster jitter; original labels are preserved and rim fitting uses unsmoothed contour bins".into());
    if !g.overlaps.is_empty() {
        evidence.push("Prototype overlap clearance is graph overlap.height times upper-piece transverse width times depth gain, in source texels; this prototype convention does not migrate production overlap units. A hidden lower piece uses its region maximum, and upper patches lift uniformly to satisfy their visible constraint windows; no hidden underside is reconstructed".into());
    }
    for i in &mut instances {
        i.confidence = confidence * if i.chart.clipped { 0.6 } else { 1. };
    }
    cancelled(cancel)?;
    Ok(SurfaceProposal {
        prototype,
        instances,
        representative_id,
        confidence,
        evidence,
        dimensions: [g.width, g.height],
        label_signature: signature(g),
    })
}
fn validate_prototype(p: &SurfacePrototype) -> Result<(), String> {
    if p.control
        .iter()
        .flatten()
        .any(|z| !z.is_finite() || z.abs() > 10.)
        || [p.depth_gain, p.edge_width, p.thickness]
            .iter()
            .any(|z| !z.is_finite() || *z < 0.)
        || p.depth_gain > 100.
        || p.edge_width > 1.
        || p.thickness > 10.
    {
        return Err("Invalid surface controls: finite bounded patch, nonnegative depth/edge/thickness required".into());
    }
    Ok(())
}
pub fn generate(
    g: &PatternGraph,
    p: &SurfaceProposal,
    cancel: &dyn Fn() -> bool,
) -> Result<SurfaceResult, String> {
    cancelled(cancel)?;
    graph::validate(g)?;
    let required: BTreeSet<_> = g
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Structural)
        .map(|r| r.id)
        .collect();
    validate_surface_overlaps(g, &required)?;
    validate_prototype(&p.prototype)?;
    if g.width < 8
        || g.height < 8
        || p.dimensions != [g.width, g.height]
        || p.label_signature != signature(g)
    {
        return Err("Surface proposal does not match graph dimensions or labels".into());
    }
    if !p.confidence.is_finite() || !(0. ..=1.).contains(&p.confidence) {
        return Err("Invalid proposal confidence".into());
    }
    let mut charts = BTreeMap::new();
    for i in &p.instances {
        let c = &i.chart;
        if !i.confidence.is_finite()
            || !(0. ..=1.).contains(&i.confidence)
            || charts.insert(i.id, i).is_some()
            || !g
                .regions
                .iter()
                .any(|r| r.id == i.id && r.role == RegionRole::Structural)
            || c.bounds
                .iter()
                .chain(c.axis.iter())
                .chain(c.across.iter())
                .any(|v| !v.is_finite())
            || (dot(c.axis, c.axis) - 1.).abs() > 0.001
            || (dot(c.across, c.across) - 1.).abs() > 0.001
            || dot(c.axis, c.across).abs() > 0.001
            || c.bounds[1] < c.bounds[0]
            || c.bounds[3] < c.bounds[2]
            || [&c.start, &c.end, &c.side_start, &c.side_end]
                .iter()
                .any(|a| a.len() != BINS || a.iter().any(|v| !v.is_finite()))
        {
            return Err("Invalid surface instance chart".into());
        }
    }
    if charts.keys().copied().collect::<BTreeSet<_>>() != required {
        return Err("Proposal must retain every fitted structural ID".into());
    }
    if charts.is_empty() || !charts.contains_key(&p.representative_id) {
        return Err("Missing representative surface instance".into());
    }
    let n = g.width * g.height;
    let mut data = vec![0.; n];
    let mut confidence = vec![0.; n];
    let distances = if p.prototype.edge_width > 0. {
        Some(relief::distance(g, cancel)?)
    } else {
        None
    };
    for y in 0..g.height {
        cancelled(cancel)?;
        for x in 0..g.width {
            let k = y * g.width + x;
            let Some(instance) = charts.get(&g.labels[k]) else {
                continue;
            };
            let c = &instance.chart;
            let s = dot([x as f32, y as f32], c.axis);
            let t = dot([x as f32, y as f32], c.across);
            let width = c.bounds[3] - c.bounds[2] + 1.;
            let length = c.bounds[1] - c.bounds[0] + 1.;
            let s_fraction = ((s - c.bounds[0]) / (length - 1.).max(1.)).clamp(0., 1.);
            let left = lerp_bins(&c.side_start, s_fraction);
            let right = lerp_bins(&c.side_end, s_fraction);
            let v = ((t - left) / (right - left).max(1.)).clamp(0., 1.);
            let first = lerp_bins(
                &c.start,
                ((t - c.bounds[2]) / (width - 1.).max(1.)).clamp(0., 1.),
            );
            let last = lerp_bins(
                &c.end,
                ((t - c.bounds[2]) / (width - 1.).max(1.)).clamp(0., 1.),
            );
            let u = ((s - first) / (last - first).max(1.)).clamp(0., 1.);
            // A half-pixel footprint leaves a visible lip while tapering to the
            // exterior across one or several pixels. The editable body is not a bevel.
            let distance = distances.as_ref().map_or(0.5, |d| d[k]);
            let edge = p.prototype.edge_width * width;
            let fade = if edge > 0. {
                let f = (distance / edge).clamp(0., 1.);
                f * f * (3. - 2. * f)
            } else {
                1.
            };
            data[k] = (evaluate_patch(&p.prototype, v, u)
                + p.prototype.thickness * p.prototype.depth_gain)
                * width
                * fade;
            confidence[k] = instance.confidence * g.confidence[k];
        }
    }
    // Follow the explicit upper/lower DAG, evaluating lower heights before
    // upper constraints. Uniformly lift each upper patch to preserve its shape.
    let mut processed = BTreeSet::new();
    let ids: BTreeSet<_> = charts.keys().copied().collect();
    let mut maxima: BTreeMap<u32, f32> = ids.iter().map(|id| (*id, f32::NEG_INFINITY)).collect();
    for y in 0..g.height {
        cancelled(cancel)?;
        for x in 0..g.width {
            let k = y * g.width + x;
            if let Some(maximum) = maxima.get_mut(&g.labels[k]) {
                *maximum = maximum.max(data[k]);
            }
        }
    }
    for _ in 0..ids.len() {
        cancelled(cancel)?;
        let ready: Vec<_> = ids
            .iter()
            .filter(|id| {
                !processed.contains(*id)
                    && g.overlaps
                        .iter()
                        .filter(|o| o.upper == **id && ids.contains(&o.lower))
                        .all(|o| processed.contains(&o.lower))
            })
            .copied()
            .collect();
        if ready.is_empty() {
            break;
        }
        for id in ready {
            let mut lift = 0f32;
            for o in g.overlaps.iter().filter(|o| o.upper == id) {
                let [l, t, r, b] = o.rect.map(|v| v as usize);
                let mut lower = f32::NEG_INFINITY;
                let mut upper = f32::INFINITY;
                for y in t..b {
                    cancelled(cancel)?;
                    for x in l..r {
                        let k = y * g.width + x;
                        if g.labels[k] == o.lower {
                            lower = lower.max(data[k]);
                        }
                        if g.labels[k] == id {
                            upper = upper.min(data[k]);
                        }
                    }
                }
                if !lower.is_finite() {
                    lower = maxima[&o.lower];
                }
                if upper.is_finite() {
                    lift = lift.max(
                        lower
                            + o.height
                                * p.prototype.depth_gain
                                * (charts[&id].chart.bounds[3] - charts[&id].chart.bounds[2] + 1.)
                            - upper,
                    );
                }
            }
            if lift > 0. {
                for y in 0..g.height {
                    cancelled(cancel)?;
                    for x in 0..g.width {
                        let k = y * g.width + x;
                        if g.labels[k] == id {
                            data[k] += lift;
                        }
                    }
                }
                if let Some(maximum) = maxima.get_mut(&id) {
                    *maximum += lift;
                }
            }
            processed.insert(id);
        }
    }
    let height = Pixels::new(g.width, g.height, 1, data)?;
    let normal = relief::normals_from_height(&height, 1. / g.width as f32, g.periodic, cancel)?;
    let confidence = Pixels::new(g.width, g.height, 1, confidence)?;
    let mut notes = p.evidence.clone();
    notes.push("Canonical height is source texels; +Y tangent normals derive at one source-texel spacing, without export normalization".into());
    Ok(SurfaceResult {
        height,
        normal,
        confidence,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reconstruction::{AnalysisEvidence, MaterialFamily};
    use std::sync::Arc;

    // Independent raster: two swept pieces with a quadratic end contour,
    // 48 px wide, a measured 8 px sag, and a straight opposite end.
    fn fixture(curved: bool) -> (Pixels, PatternGraph) {
        let (w, h) = (128, 100);
        let mut labels = vec![0; w * h];
        for id in 1..=2u32 {
            let left = 8 + (id as usize - 1) * 60;
            for x in left..left + 48 {
                let v = (x - left) as f32 / 47.;
                let bottom = 74
                    + if curved {
                        (32. * v * (1. - v)).round() as usize
                    } else {
                        0
                    };
                for y in 12..=bottom {
                    labels[y * w + x] = id;
                }
            }
        }
        let mut g = PatternGraph {
            width: w,
            height: h,
            family: MaterialFamily::Auto,
            periodic: false,
            labels: Arc::new(labels),
            confidence: Arc::new(vec![0.9; w * h]),
            regions: vec![],
            groups: vec![],
            adjacency: vec![],
            overlaps: vec![],
            next_id: 3,
            evidence: AnalysisEvidence {
                orientation: std::f32::consts::FRAC_PI_2,
                confidence: 0.9,
                ..Default::default()
            },
        };
        graph::rebuild(&mut g).unwrap();
        (Pixels::new(w, h, 3, vec![0.5; w * h * 3]).unwrap(), g)
    }
    #[test]
    fn surface_midpoint_controls_bend_the_body() {
        let p = SurfacePrototype {
            control: [[0., 0.4, 0.4, 0.]; 4],
            ..Default::default()
        };
        assert!((evaluate_patch(&p, 0.5, 0.5) - 0.3).abs() < 1e-6);
        assert!(evaluate_patch(&p, 0.25, 0.5) > 0.2);
        assert_eq!(evaluate_patch(&p, 0., 0.5), 0.);
    }
    #[test]
    fn surface_measured_rim_changes_interior_crown_and_normal_signs() {
        let (source, g) = fixture(true);
        let p = propose(&source, &g, None, &|| false).unwrap();
        let (_, flat) = fixture(false);
        let q = propose(&source, &flat, None, &|| false).unwrap();
        assert!(
            (evaluate_patch(&p.prototype, 0.5, 0.5) - evaluate_patch(&q.prototype, 0.5, 0.5)).abs()
                > 0.02
        );
        let r = generate(&g, &p, &|| false).unwrap();
        assert!(r.height.data[45 * 128 + 32] > r.height.data[45 * 128 + 20] + 1.);
        assert!(r.normal.pixel(20, 45)[0] < 0.49);
        assert!(r.normal.pixel(44, 45)[0] > 0.51);
    }
    #[test]
    fn surface_paint_is_not_shape_and_edits_propagate_in_physical_units() {
        let (mut source, g) = fixture(true);
        let mut p = propose(&source, &g, Some(1), &|| false).unwrap();
        let a = generate(&g, &p, &|| false).unwrap();
        for (i, v) in source.data.iter_mut().enumerate() {
            *v = (i % 17) as f32 / 16.;
        }
        let repaint = propose(&source, &g, Some(1), &|| false).unwrap();
        assert_eq!(a.height, generate(&g, &repaint, &|| false).unwrap().height);
        p.prototype.control = [[0.125; 4]; 4];
        p.prototype.thickness = 0.;
        p.prototype.edge_width = 0.;
        let b = generate(&g, &p, &|| false).unwrap();
        for x in [32, 92] {
            assert!((b.height.data[45 * 128 + x] - 6.).abs() < 0.2);
        }
        p.prototype.depth_gain = 2.;
        let c = generate(&g, &p, &|| false).unwrap();
        assert!((c.height.data[45 * 128 + 32] - 12.).abs() < 0.4);
    }
    #[test]
    fn surface_rejects_bad_controls_graphs_and_cancellation() {
        let (source, mut g) = fixture(true);
        assert!(propose(&source, &g, None, &|| true).is_err());
        let mut p = propose(&source, &g, None, &|| false).unwrap();
        assert!(generate(&g, &p, &|| true).is_err());
        p.prototype.control[1][1] = f32::NAN;
        assert!(generate(&g, &p, &|| false).is_err());
        Arc::make_mut(&mut g.labels).pop();
        assert!(propose(&source, &g, None, &|| false).is_err());
    }
    #[test]
    fn surface_appearance_and_unknown_are_not_inflated() {
        let (source, mut g) = fixture(false);
        g.regions[0].role = RegionRole::Appearance;
        g.regions[1].role = RegionRole::Unknown;
        assert!(propose(&source, &g, None, &|| false).is_err());
    }
    #[test]
    fn surface_chart_position_tracks_curved_end_and_width() {
        let (source, g) = fixture(true);
        let p = propose(&source, &g, Some(1), &|| false).unwrap();
        let i = &p.instances[0];
        assert!((i.width_texels() - 48.).abs() < 0.01);
        let mid = i.position(0.5, 0.5);
        let end = i.position(0.5, 1.);
        assert!((mid[0] - 31.5).abs() < 0.1 && (mid[1] - 47.).abs() < 1.);
        assert!((end[1] - 82.).abs() < 1.);
    }
    #[test]
    fn surface_transposition_preserves_object_geometry_and_normal_units() {
        let (source, g) = fixture(true);
        let p = propose(&source, &g, None, &|| false).unwrap();
        let a = generate(&g, &p, &|| false).unwrap();
        let mut t = g.clone();
        t.width = g.height;
        t.height = g.width;
        t.labels = Arc::new(
            (0..t.width * t.height)
                .map(|i| g.labels[(i % t.width) * g.width + i / t.width])
                .collect(),
        );
        t.confidence = Arc::new(vec![0.9; t.width * t.height]);
        t.evidence.orientation = 0.;
        graph::rebuild(&mut t).unwrap();
        let source = Pixels::new(t.width, t.height, 3, vec![0.5; t.width * t.height * 3]).unwrap();
        let q = propose(&source, &t, None, &|| false).unwrap();
        let b = generate(&t, &q, &|| false).unwrap();
        for y in 20..70 {
            for x in 12..53 {
                assert!(
                    (a.height.data[y * g.width + x] - b.height.data[x * t.width + y]).abs() < 0.001
                );
                let na = a.normal.pixel(x, y);
                let nb = b.normal.pixel(y, x);
                assert!((na[0] + nb[1] - 1.).abs() < 0.001);
                assert!((na[1] + nb[0] - 1.).abs() < 0.001);
            }
        }
    }
    #[test]
    fn surface_compact_weak_evidence_is_an_explicit_prior() {
        let (source, g) = fixture(false);
        let p = propose(&source, &g, None, &|| false).unwrap();
        assert!(p.confidence < 0.35);
        assert!(p.evidence.iter().any(|n| n.contains("prior")));
        let result = generate(&g, &p, &|| false).unwrap();
        assert!(result.height.data[45 * 128 + 32] > result.height.data[45 * 128 + 20]);
    }
    #[test]
    fn surface_deserialized_charts_cannot_omit_ids_or_change_the_frame_metric() {
        let (source, g) = fixture(true);
        let p = propose(&source, &g, None, &|| false).unwrap();
        let mut json = serde_json::to_value(&p).unwrap();
        json["instances"].as_array_mut().unwrap().pop();
        let incomplete: SurfaceProposal = serde_json::from_value(json).unwrap();
        assert!(generate(&g, &incomplete, &|| false).is_err());
        let mut json = serde_json::to_value(&p).unwrap();
        json["instances"][0]["chart"]["axis"] = serde_json::json!([0., 0.]);
        let collapsed: SurfaceProposal = serde_json::from_value(json).unwrap();
        assert!(generate(&g, &collapsed, &|| false).is_err());
    }
    #[test]
    fn surface_supported_repeat_supplies_rim_evidence_to_a_warped_representative() {
        let (source, mut g) = fixture(true);
        let labels = Arc::make_mut(&mut g.labels);
        for y in 12..83 {
            for x in 8..56 {
                let narrow = if !(30..64).contains(&y) { 5 } else { 0 };
                if x < 8 + narrow || x >= 56 - narrow {
                    labels[y * 128 + x] = 0;
                }
            }
        }
        graph::rebuild(&mut g).unwrap();
        let p = propose(&source, &g, Some(1), &|| false).unwrap();
        assert!(
            p.confidence > 0.4,
            "one warped representative must not veto supported rim observations on its repeats"
        );
    }
    #[test]
    fn surface_raster_side_jitter_does_not_corrugate_the_interior() {
        let (source, mut g) = fixture(false);
        let labels = Arc::make_mut(&mut g.labels);
        for y in 12..75 {
            for x in 4..60 {
                labels[y * 128 + x] = 0;
            }
            let shift = if y / 3 % 2 == 0 { 2 } else { -2 };
            for x in (8 + shift)..(56 + shift) {
                labels[y * 128 + x as usize] = 1;
            }
        }
        graph::rebuild(&mut g).unwrap();
        let mut p = propose(&source, &g, Some(1), &|| false).unwrap();
        p.prototype.control = [[0., 0.32, 0.32, 0.]; 4];
        p.prototype.edge_width = 0.;
        p.prototype.thickness = 0.;
        let r = generate(&g, &p, &|| false).unwrap();
        let roughness = (22..65)
            .map(|y| {
                (r.height.data[(y - 1) * 128 + 24] - 2. * r.height.data[y * 128 + 24]
                    + r.height.data[(y + 1) * 128 + 24])
                    .abs()
            })
            .sum::<f32>()
            / 43.;
        assert!(
            roughness < 0.04,
            "raster contour jitter leaked into body curvature: {roughness}"
        );
    }
    #[test]
    fn surface_overlap_uses_hidden_lower_maximum_and_upper_width_clearance() {
        let (source, mut g) = fixture(true);
        // Only the upper label is visible inside this valid constraint window.
        g.overlaps.push(crate::reconstruction::Overlap {
            upper: 1,
            lower: 2,
            rect: [8, 12, 9, 13],
            height: 0.125,
        });
        let mut p = propose(&source, &g, None, &|| false).unwrap();
        p.prototype.control = [[0.; 4]; 4];
        p.prototype.thickness = 0.;
        p.prototype.depth_gain = 2.;
        let r = generate(&g, &p, &|| false).unwrap();
        // .125 * 48 source texels of upper width * depth gain 2 = 12 texels.
        assert!((r.height.data[12 * 128 + 8] - 12.).abs() < 0.001);
        assert_eq!(r.height.data[45 * 128 + 92], 0.);
    }
    #[test]
    fn surface_overlap_chains_use_updated_lower_maxima_in_either_input_order() {
        let (source, mut g) = fixture(false);
        let labels = Arc::make_mut(&mut g.labels);
        for y in 45..75 {
            for x in 68..116 {
                labels[y * 128 + x] = 3;
            }
        }
        graph::rebuild(&mut g).unwrap();
        g.overlaps = vec![
            crate::reconstruction::Overlap {
                upper: 1,
                lower: 2,
                rect: [8, 12, 9, 13],
                height: 0.125,
            },
            crate::reconstruction::Overlap {
                upper: 2,
                lower: 3,
                rect: [68, 12, 69, 13],
                height: 0.125,
            },
        ];
        let mut p = propose(&source, &g, None, &|| false).unwrap();
        p.prototype.control = [[0.; 4]; 4];
        p.prototype.thickness = 0.;
        let a = generate(&g, &p, &|| false).unwrap();
        // A 6-texel lift propagates from 3 -> 2, then 12 texels from 2 -> 1.
        assert!((a.height.data[12 * 128 + 8] - 12.).abs() < 0.001);
        assert!((a.height.data[12 * 128 + 68] - 6.).abs() < 0.001);
        g.overlaps.reverse();
        let b = generate(&g, &p, &|| false).unwrap();
        assert_eq!(a.height, b.height);
    }
    #[test]
    fn surface_rejects_overlap_constraints_on_unmodelled_roles() {
        let (source, mut g) = fixture(false);
        let p = propose(&source, &g, None, &|| false).unwrap();
        g.regions[1].role = RegionRole::Unknown;
        g.overlaps.push(crate::reconstruction::Overlap {
            upper: 1,
            lower: 2,
            rect: [8, 12, 9, 13],
            height: 0.125,
        });
        let error = propose(&source, &g, None, &|| false).unwrap_err();
        assert!(error.contains("overlap") && error.contains("structural"));
        let error = generate(&g, &p, &|| false).unwrap_err();
        assert!(error.contains("overlap") && error.contains("structural"));
    }
}
