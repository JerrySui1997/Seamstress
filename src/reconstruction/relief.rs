//! Piece geometry in one shared height unit. Normals always derive from canonical float height.
use super::*;
use std::time::Instant;

pub(crate) fn validate_image(p: &Pixels, channels: Option<usize>) -> Result<(), String> {
    if p.width < 8
        || p.height < 8
        || p.width.checked_mul(p.height).is_none_or(|n| n > 40_000_000)
        || !(1..=4).contains(&p.channels)
        || channels.is_some_and(|c| p.channels != c)
        || p.width
            .checked_mul(p.height)
            .and_then(|n| n.checked_mul(p.channels))
            != Some(p.data.len())
        || p.data.iter().any(|v| !v.is_finite())
    {
        Err("Invalid reconstruction image dimensions, channels or samples".into())
    } else {
        Ok(())
    }
}
pub(crate) fn validate_graph(p: &Pixels, g: &PatternGraph) -> Result<(), String> {
    let n = p.width * p.height;
    if g.width != p.width
        || g.height != p.height
        || g.labels.len() != n
        || g.confidence.len() != n
        || g.confidence
            .iter()
            .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
    {
        return Err("Pattern graph does not match the source".into());
    }
    Ok(())
}
pub(crate) fn validate_modifier(m: &RegionModifier) -> Result<(), String> {
    super::validate_modifier(m)
}
pub fn normals_from_height(
    height: &Pixels,
    relief_scale: f32,
    periodic: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Pixels, String> {
    validate_image(height, Some(1))?;
    // This is the encoded map's effective scale, including the affine range.
    // It can legitimately exceed the bounded artist setting for a deep patch.
    if !relief_scale.is_finite() || relief_scale < 0. {
        return Err("Invalid physical relief scale".into());
    }
    cancelled(cancel)?;
    let (w, h) = (height.width, height.height);
    let mut data = vec![0.; w * h * 3];
    let sample = |x: isize, y: isize| height.data[index(x, y, w, h, periodic)];
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let x = x as isize;
            let y = y as isize;
            // UV width is one; UV height is h/w. Both axes have physical pixel spacing 1/w.
            let dx = if !periodic && x == 0 {
                sample(1, y) - sample(0, y)
            } else if !periodic && x == w as isize - 1 {
                sample(x, y) - sample(x - 1, y)
            } else {
                (sample(x + 1, y) - sample(x - 1, y)) * 0.5
            };
            let dy = if !periodic && y == 0 {
                sample(x, 1) - sample(x, 0)
            } else if !periodic && y == h as isize - 1 {
                sample(x, y) - sample(x, y - 1)
            } else {
                (sample(x, y + 1) - sample(x, y - 1)) * 0.5
            };
            let nx = -dx as f64 * w as f64 * relief_scale as f64;
            let ny = dy as f64 * w as f64 * relief_scale as f64;
            let inv = (nx * nx + ny * ny + 1.).sqrt().recip();
            let i = (y as usize * w + x as usize) * 3;
            data[i] = (0.5 + nx * inv * 0.5) as f32;
            data[i + 1] = (0.5 + ny * inv * 0.5) as f32;
            data[i + 2] = (0.5 + inv * 0.5) as f32;
        }
    }
    Pixels::new(w, h, 3, data)
}
pub(crate) fn index(x: isize, y: isize, w: usize, h: usize, periodic: bool) -> usize {
    let x = if periodic {
        x.rem_euclid(w as isize)
    } else {
        x.clamp(0, w as isize - 1)
    };
    let y = if periodic {
        y.rem_euclid(h as isize)
    } else {
        y.clamp(0, h as isize - 1)
    };
    y as usize * w + x as usize
}

#[derive(Default)]
struct Fit {
    n: f64,
    sx: f64,
    sy: f64,
    xx: f64,
    xy: f64,
    yy: f64,
    circle: [f64; 4],
    cx: f32,
    cy: f32,
    wrap: [bool; 2],
    c: f32,
    s: f32,
    min: [f32; 2],
    max: [f32; 2],
}
impl Fit {
    fn delta(&self, x: usize, y: usize, w: usize, h: usize) -> [f32; 2] {
        let mut d = [x as f32 - self.cx, y as f32 - self.cy];
        for (a, size) in [w, h].into_iter().enumerate() {
            if self.wrap[a] {
                d[a] = (d[a] + size as f32 * 0.5).rem_euclid(size as f32) - size as f32 * 0.5;
            }
        }
        d
    }
}
fn fits(g: &PatternGraph, cancel: &dyn Fn() -> bool) -> Result<BTreeMap<u32, Fit>, String> {
    let mut fits = BTreeMap::<u32, Fit>::new();
    for y in 0..g.height {
        cancelled(cancel)?;
        for x in 0..g.width {
            let f = fits.entry(g.labels[y * g.width + x]).or_default();
            f.n += 1.;
            f.sx += x as f64;
            f.sy += y as f64;
            if g.periodic {
                let a = x as f64 / g.width as f64 * std::f64::consts::TAU;
                let b = y as f64 / g.height as f64 * std::f64::consts::TAU;
                f.circle[0] += a.cos();
                f.circle[1] += a.sin();
                f.circle[2] += b.cos();
                f.circle[3] += b.sin();
            }
        }
    }
    for f in fits.values_mut() {
        f.cx = (f.sx / f.n) as f32;
        f.cy = (f.sy / f.n) as f32;
        for (a, size) in [g.width, g.height].into_iter().enumerate() {
            let (c, s) = (f.circle[a * 2], f.circle[a * 2 + 1]);
            if g.periodic && (c * c + s * s).sqrt() > f.n * 0.1 {
                let center = (s.atan2(c).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU
                    * size as f64) as f32;
                if a == 0 {
                    f.cx = center;
                } else {
                    f.cy = center;
                }
                f.wrap[a] = true;
            }
        }
        f.sx = 0.;
        f.sy = 0.;
    }
    for y in 0..g.height {
        cancelled(cancel)?;
        for x in 0..g.width {
            let f = fits.get_mut(&g.labels[y * g.width + x]).unwrap();
            let [dx, dy] = f.delta(x, y, g.width, g.height);
            let (dx, dy) = (dx as f64, dy as f64);
            f.sx += dx;
            f.sy += dy;
            f.xx += dx * dx;
            f.xy += dx * dy;
            f.yy += dy * dy;
        }
    }
    for f in fits.values_mut() {
        let cx = f.sx / f.n;
        let cy = f.sy / f.n;
        let a =
            0.5 * (2. * (f.xy / f.n - cx * cy)).atan2(f.xx / f.n - cx * cx - f.yy / f.n + cy * cy);
        f.c = a.cos() as f32;
        f.s = a.sin() as f32;
        f.min = [f32::INFINITY; 2];
        f.max = [f32::NEG_INFINITY; 2];
    }
    for y in 0..g.height {
        cancelled(cancel)?;
        for x in 0..g.width {
            let f = fits.get_mut(&g.labels[y * g.width + x]).unwrap();
            let [dx, dy] = f.delta(x, y, g.width, g.height);
            let p = [dx * f.c + dy * f.s, -dx * f.s + dy * f.c];
            for a in 0..2 {
                f.min[a] = f.min[a].min(p[a]);
                f.max[a] = f.max[a].max(p[a]);
            }
        }
    }
    Ok(fits)
}
pub(crate) fn distance(g: &PatternGraph, cancel: &dyn Fn() -> bool) -> Result<Vec<f32>, String> {
    let (w, h) = (g.width, g.height);
    let mut d = vec![(w.max(h) + 1) as f32; w * h];
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let i = y * w + x;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as isize + dx, y as isize + dy);
                if (!g.periodic && (nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize))
                    || g.labels[index(nx, ny, w, h, g.periodic)] != g.labels[i]
                {
                    d[i] = 0.5;
                }
            }
        }
    }
    // Chamfer sweeps, repeated for wrap propagation. Only equal IDs share distances.
    for _ in 0..if g.periodic { 3 } else { 1 } {
        for reverse in [false, true] {
            for row in 0..h {
                cancelled(cancel)?;
                let y = if reverse { h - 1 - row } else { row };
                for col in 0..w {
                    let x = if reverse { w - 1 - col } else { col };
                    let i = y * w + x;
                    for (dx, dy, cost) in if reverse {
                        [
                            (1, 0, 1.),
                            (0, 1, 1.),
                            (1, 1, std::f32::consts::SQRT_2),
                            (-1, 1, std::f32::consts::SQRT_2),
                        ]
                    } else {
                        [
                            (-1, 0, 1.),
                            (0, -1, 1.),
                            (-1, -1, std::f32::consts::SQRT_2),
                            (1, -1, std::f32::consts::SQRT_2),
                        ]
                    } {
                        let j = index(x as isize + dx, y as isize + dy, w, h, g.periodic);
                        if g.labels[i] == g.labels[j] {
                            d[i] = d[i].min(d[j] + cost);
                        }
                    }
                }
            }
        }
    }
    Ok(d)
}
fn smoothstep(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

/// Appearance is an authoring identity, never a hole in structural geometry.
/// A deterministic multi-source geodesic fill traverses Appearance pixels only;
/// Unknown IDs remain unresolved and are never bridges between supports.
fn structural_support(
    g: &PatternGraph,
    cancel: &dyn Fn() -> bool,
) -> Result<(PatternGraph, bool), String> {
    let appearance: std::collections::BTreeSet<_> = g
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Appearance)
        .map(|r| r.id)
        .collect();
    if appearance.is_empty() {
        return Ok((g.clone(), false));
    }
    let structural: std::collections::BTreeSet<_> = g
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Structural)
        .map(|r| r.id)
        .collect();
    let (w, h) = (g.width, g.height);
    let mut labels = (*g.labels).clone();
    let mut queue = std::collections::VecDeque::<u32>::new();
    let mut ambiguous = false;
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let i = y * w + x;
            if !appearance.contains(&g.labels[i]) {
                continue;
            }
            labels[i] = 0;
            let mut parent = 0;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let j = index(x as isize + dx, y as isize + dy, w, h, g.periodic);
                let id = g.labels[j];
                if structural.contains(&id) {
                    if parent != 0 && parent != id {
                        ambiguous = true;
                    }
                    parent = if parent == 0 { id } else { parent.min(id) };
                }
            }
            if parent != 0 {
                labels[i] = parent;
                queue.push_back(i as u32);
            }
        }
    }
    let mut count = 0usize;
    while let Some(i) = queue.pop_front() {
        count += 1;
        if count % 4096 == 0 {
            cancelled(cancel)?;
        }
        let i = i as usize;
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        let parent = labels[i];
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let j = index(x + dx, y + dy, w, h, g.periodic);
            if !appearance.contains(&g.labels[j]) {
                continue;
            }
            if labels[j] == 0 {
                labels[j] = parent;
                queue.push_back(j as u32);
            } else if labels[j] != parent {
                ambiguous = true;
            }
        }
    }
    let mut support = g.clone();
    support.labels = Arc::new(labels);
    Ok((support, ambiguous))
}

// Matrix-free screened Poisson relaxation. Coarse solves supply low-frequency global
// corrections; full-resolution constraints and region boundaries remain authoritative.
fn screened(
    target: &[f32],
    labels: &[u32],
    w: usize,
    h: usize,
    periodic: bool,
    strength: &BTreeMap<u32, f32>,
    iterations: u32,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<f32>, String> {
    if strength.values().all(|v| *v <= 0.) || iterations == 0 {
        return Ok(target.to_vec());
    }
    let mut out = if w.min(h) >= 32 {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let mut coarse = vec![0.; cw * ch];
        let mut ids = vec![0; cw * ch];
        for y in 0..ch {
            cancelled(cancel)?;
            for x in 0..cw {
                let i = (y * 2).min(h - 1) * w + (x * 2).min(w - 1);
                coarse[y * cw + x] = target[i];
                ids[y * cw + x] = labels[i];
            }
        }
        let low = screened(
            &coarse,
            &ids,
            cw,
            ch,
            periodic,
            strength,
            (iterations / 2).max(2),
            cancel,
        )?;
        let mut out = target.to_vec();
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                let c = (y / 2) * cw + x / 2;
                if ids[c] == labels[y * w + x] {
                    out[y * w + x] = low[c] + target[y * w + x] - coarse[c];
                }
            }
        }
        out
    } else {
        target.to_vec()
    };
    // Red/black Gauss-Seidel needs one full plane instead of a dense system or Jacobi pair.
    for _ in 0..iterations {
        cancelled(cancel)?;
        for parity in 0..2 {
            for y in 0..h {
                cancelled(cancel)?;
                for x in 0..w {
                    if (x + y) % 2 != parity {
                        continue;
                    }
                    let i = y * w + x;
                    let lambda = strength.get(&labels[i]).copied().unwrap_or(0.) * 2.;
                    let mut sum = 0.;
                    let mut n = 0.;
                    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        let j = index(x as isize + dx, y as isize + dy, w, h, periodic);
                        if labels[i] == labels[j] {
                            sum += out[j];
                            n += 1.;
                        }
                    }
                    out[i] = (target[i] + lambda * sum) / (1. + lambda * n);
                }
            }
        }
    }
    Ok(out)
}

pub fn generate(
    source: &Pixels,
    graph: &PatternGraph,
    settings: &ReconstructionSettings,
    repairs: &[Repair],
    imported_height: Option<&Pixels>,
    imported_normal: Option<&Pixels>,
    cancel: &dyn Fn() -> bool,
) -> Result<MaterialBundle, String> {
    let start = Instant::now();
    cancelled(cancel)?;
    validate_image(source, None)?;
    validate_graph(source, graph)?;
    super::graph::validate(graph)?;
    cancelled(cancel)?;
    super::validate_settings(settings)?;
    for r in &graph.regions {
        validate_modifier(effective_modifier(r, graph, settings))?;
    }
    if !settings.relief_scale.is_finite()
        || !(0. ..=10.).contains(&settings.relief_scale)
        || settings.solve_iterations > 512
        || !settings.shading_detail.is_finite()
        || !(0. ..=1.).contains(&settings.shading_detail)
    {
        return Err("Invalid relief scale or solve limits".into());
    }
    for (p, c) in [(imported_height, 1), (imported_normal, 3)] {
        if let Some(p) = p {
            validate_image(p, Some(c))?;
            if (p.width, p.height) != (source.width, source.height) {
                return Err("Imported geometry dimensions must match colour".into());
            }
            if p.data.iter().any(|v| !(0. ..=1.).contains(v)) {
                return Err("Imported geometry must be normalized".into());
            }
        }
    }
    let (colour, g, repair_mask) = super::repair::apply(source, graph, repairs, cancel)?;
    let (w, h) = (g.width, g.height);
    let mut notes = vec![];
    let mut surface_summary = None;
    let mut surface_confidence = None;
    let repaired_height = if settings.imported_geometry && !repairs.is_empty() {
        imported_height
            .map(|p| super::repair::apply(p, graph, repairs, cancel).map(|v| v.0))
            .transpose()?
    } else {
        None
    };
    let repaired_normal = if settings.imported_geometry && !repairs.is_empty() {
        imported_normal
            .map(|p| super::repair::apply(p, graph, repairs, cancel).map(|v| v.0))
            .transpose()?
    } else {
        None
    };
    let imported_height = repaired_height.as_ref().or(imported_height);
    let imported_normal = repaired_normal.as_ref().or(imported_normal);
    if settings.imported_geometry && imported_height.is_none() && imported_normal.is_none() {
        return Err("Imported geometry requires at least one imported cue".into());
    }
    let mut height = if let Some(surface_settings) = &settings.surface {
        let mut proposal =
            super::surface::propose(&colour, &g, surface_settings.representative_id, cancel)?;
        surface_summary = Some(super::surface::SurfaceSummary {
            representative_id: proposal.representative_id,
            confidence: proposal.confidence,
            automatic: proposal.prototype.clone(),
            evidence: proposal.evidence.clone(),
        });
        if let Some(patch) = &surface_settings.prototype {
            proposal.prototype = patch.clone();
        }
        let result = super::surface::generate(&g, &proposal, cancel)?;
        notes.extend(result.notes);
        notes.push("Representative surface controls own geometry; legacy profile, smoothing and painted detail controls are not mixed into this mode".into());
        surface_confidence = Some(result.confidence);
        let mut height = result.height;
        // Canonical surface heights are source texels. Production common units
        // multiply by relief_scale over UV width one, so divide exactly once.
        let units = w as f32 * settings.relief_scale;
        for row in height.data.chunks_mut(w) {
            cancelled(cancel)?;
            for v in row {
                *v /= units;
            }
        }
        height
    } else if settings.imported_geometry && imported_height.is_some() {
        let p = imported_height.unwrap();
        if imported_normal.is_some() {
            notes.push("Imported normal is available as a line cue; canonical normals are derived from imported height".into());
        }
        p.clone()
    } else {
        let (support, ambiguous) = structural_support(&g, cancel)?;
        if ambiguous {
            notes.push("Appearance support uses nearest structural IDs; multiple candidate parents are geometric estimates, not semantic certainty".into());
        }
        let g = &support;
        let fitted = fits(&g, cancel)?;
        let distances = distance(&g, cancel)?;
        let mods: BTreeMap<u32, &RegionModifier> = g
            .regions
            .iter()
            .filter(|r| r.role == RegionRole::Structural)
            .map(|r| (r.id, effective_modifier(r, &g, settings)))
            .collect();
        let mut data = vec![settings.modifier.elevation; w * h];
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                let i = y * w + x;
                let id = g.labels[i];
                let Some(m) = mods.get(&id) else {
                    continue;
                };
                let f = &fitted[&id];
                let [dx, dy] = f.delta(x, y, w, h);
                let local = [dx * f.c + dy * f.s, -dx * f.s + dy * f.c];
                let u = (2. * (local[0] - (f.min[0] + f.max[0]) * 0.5)
                    / (f.max[0] - f.min[0] + 1.))
                    .clamp(-1., 1.);
                let v = (2. * (local[1] - (f.min[1] + f.max[1]) * 0.5)
                    / (f.max[1] - f.min[1] + 1.))
                    .clamp(-1., 1.);
                let profile = match m.profile {
                    ShapeProfile::Flat => 0.,
                    ShapeProfile::Rounded => (1. - u * u - v * v).max(0.).sqrt(),
                    ShapeProfile::Cylindrical => (1. - v * v).max(0.).sqrt(),
                    ShapeProfile::Roof => (v + 1.) * 0.5,
                    ShapeProfile::Weave => (1. - v * v).max(0.).sqrt(),
                };
                let conservative = if g.family == MaterialFamily::Continuous {
                    0.1
                } else {
                    1.
                };
                let edge = if m.bevel > 0. {
                    smoothstep(distances[i] / m.bevel)
                } else {
                    1.
                };
                let groove = if m.groove_width > 0. {
                    m.groove_depth * (1. - smoothstep(distances[i] / m.groove_width))
                } else {
                    0.
                };
                let hash = (id as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ settings.seed;
                let variation =
                    ((hash >> 32) as u32 as f32 / u32::MAX as f32 - 0.5) * m.variation * 0.1;
                let mut z = m.elevation
                    + conservative
                        * (m.amplitude * profile * edge
                            + m.tilt[0] * u * 0.5
                            + m.tilt[1] * v * 0.5
                            - groove
                            + variation);
                if m.detail > 0. || settings.shading_detail > 0. {
                    let p = colour.pixel(x, y);
                    let lum = if p.len() >= 3 {
                        p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722
                    } else {
                        p[0]
                    };
                    let mut average = 0.;
                    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        let j = index(x as isize + dx, y as isize + dy, w, h, g.periodic);
                        let p = &colour.data[j * colour.channels..(j + 1) * colour.channels];
                        average += if p.len() >= 3 {
                            p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722
                        } else {
                            p[0]
                        };
                    }
                    z += (lum - average * 0.25)
                        * (m.detail + settings.shading_detail).min(1.)
                        * 0.02
                        * conservative;
                }
                data[i] = z;
            }
        }
        drop(distances);
        let strength = g
            .regions
            .iter()
            .filter(|r| r.role == RegionRole::Structural)
            .map(|r| (r.id, effective_modifier(r, &g, settings).smoothing))
            .collect();
        let mut data = screened(
            &data,
            &g.labels,
            w,
            h,
            g.periodic,
            &strength,
            settings.solve_iterations,
            cancel,
        )?;
        // Solve lower pieces before upper ones, independently of authoring order.
        let mut dependencies: BTreeMap<u32, usize> = g.regions.iter().map(|r| (r.id, 0)).collect();
        let mut children = BTreeMap::<u32, Vec<u32>>::new();
        let mut rank = BTreeMap::<u32, usize>::new();
        for o in &g.overlaps {
            *dependencies.get_mut(&o.upper).unwrap() += 1;
            children.entry(o.lower).or_default().push(o.upper);
        }
        let mut queue: std::collections::VecDeque<u32> = dependencies
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(&id, _)| id)
            .collect();
        while let Some(id) = queue.pop_front() {
            cancelled(cancel)?;
            let depth = rank.get(&id).copied().unwrap_or(0);
            if let Some(ids) = children.get(&id) {
                for &upper in ids {
                    let entry = rank.entry(upper).or_default();
                    *entry = (*entry).max(depth + 1);
                    let n = dependencies.get_mut(&upper).unwrap();
                    *n -= 1;
                    if *n == 0 {
                        queue.push_back(upper);
                    }
                }
            }
        }
        let mut overlaps: Vec<_> = g.overlaps.iter().collect();
        overlaps.sort_by_key(|o| {
            (
                rank.get(&o.upper).copied().unwrap_or(0),
                o.upper,
                o.lower,
                o.rect,
            )
        });
        let mut maxima = BTreeMap::<u32, f32>::new();
        for (y, row) in data.chunks_exact(w).enumerate() {
            cancelled(cancel)?;
            for (x, &v) in row.iter().enumerate() {
                let entry = maxima
                    .entry(g.labels[y * w + x])
                    .or_insert(f32::NEG_INFINITY);
                *entry = entry.max(v);
            }
        }
        // Explicit inequalities use the same shared units. A fully occluded lower
        // piece contributes its region maximum when absent from the overlap window.
        for overlap in overlaps {
            cancelled(cancel)?;
            let [l, t, r, b] = overlap.rect.map(|v| v as usize);
            if l >= r
                || t >= b
                || r > w
                || b > h
                || !overlap.height.is_finite()
                || overlap.height < 0.
                || overlap.height > 1.
            {
                return Err("Invalid overlap constraint".into());
            }
            let local = (t..b)
                .flat_map(|y| (l..r).map(move |x| y * w + x))
                .filter(|&i| g.labels[i] == overlap.lower)
                .map(|i| data[i])
                .fold(f32::NEG_INFINITY, f32::max);
            let lower = if local.is_finite() {
                local
            } else {
                maxima.get(&overlap.lower).copied().unwrap_or(0.)
            };
            for y in t..b {
                cancelled(cancel)?;
                for x in l..r {
                    let i = y * w + x;
                    if g.labels[i] == overlap.upper {
                        data[i] = data[i].max(lower + overlap.height);
                        let m = maxima.get_mut(&overlap.upper).unwrap();
                        *m = m.max(data[i]);
                    }
                }
            }
        }
        Pixels::new(w, h, 1, data)?
    };
    // A single affine encoding preserves relative heights for both geometry
    // modes. Its inverse is retained for normals, previews, reload and export.
    let min = height.data.iter().copied().fold(0., f32::min);
    let max = height.data.iter().copied().fold(1., f32::max);
    if min < 0. || max > 1. {
        for row in height.data.chunks_mut(w) {
            cancelled(cancel)?;
            for v in row {
                *v = (*v - min) / (max - min);
            }
        }
        notes.push(format!("height_encoding:[{min},{}]", max - min));
    }
    let range = notes
        .iter()
        .find_map(|n| n.strip_prefix("height_encoding:"))
        .and_then(|s| serde_json::from_str::<[f32; 2]>(s).ok())
        .map(|v| v[1])
        .unwrap_or(1.);
    height.bits = 16;
    let normal = normals_from_height(&height, settings.relief_scale * range, g.periodic, cancel)?;
    let line_height = if settings.imported_geometry && imported_height.is_none() {
        None
    } else {
        Some(&height)
    };
    let line_normal = if settings.imported_geometry {
        imported_normal.or(Some(&normal))
    } else {
        Some(&normal)
    };
    if settings.imported_geometry && imported_height.is_none() {
        notes.push("Lines use imported normals; relief uses region geometry".into());
    }
    let (lines, ink, feature_masks) = if settings.imported_geometry && imported_normal.is_some() {
        notes.push("Imported-normal feature retained for exact offline family export".into());
        super::lines::extract_imported(
            &colour,
            line_height,
            line_normal,
            &g,
            &settings.lines,
            &settings.modifier,
            cancel,
        )?
    } else {
        super::lines::extract_with_modifier(
            &colour,
            line_height,
            line_normal,
            &g,
            &settings.lines,
            &settings.modifier,
            cancel,
        )?
    };
    let confidence = match surface_confidence {
        Some(confidence) => confidence,
        None => Pixels::new(w, h, 1, (*g.confidence).clone())?,
    };
    Ok(MaterialBundle {
        graph: Arc::new(g),
        colour: Arc::new(colour),
        height: Arc::new(height),
        normal: Arc::new(normal),
        lines: Arc::new(lines),
        ink: Arc::new(ink),
        repair_mask: Arc::new(repair_mask),
        confidence: Arc::new(confidence),
        feature_masks,
        metrics: BundleMetrics {
            elapsed_ms: start.elapsed().as_millis() as u64,
            estimated_working_bytes: (w * h * 100) as u64,
            regions: graph.regions.len(),
            notes,
            surface: surface_summary,
        },
    })
}
