//! Independent geometry/identity/paint cues combined into scalar coverage and transparent ink.
use super::relief::{index, validate_graph, validate_image, validate_modifier};
use super::*;

fn luma(p: &Pixels, i: usize) -> f32 {
    let c = &p.data[i * p.channels..(i + 1) * p.channels];
    if p.channels >= 3 {
        c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
    } else {
        c[0]
    }
}
fn hysteresis(
    cue: &mut [f32],
    w: usize,
    h: usize,
    periodic: bool,
    threshold: f32,
    strength: f32,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let low = threshold * 0.5;
    let mut queue = std::collections::VecDeque::<u32>::new();
    for (y, row) in cue.chunks_exact_mut(w).enumerate() {
        cancelled(cancel)?;
        for (x, v) in row.iter_mut().enumerate() {
            if *v >= threshold && *v > 0. {
                *v = -*v;
                queue.push_back((y * w + x) as u32);
            }
        }
    }
    let mut count = 0usize;
    while let Some(i) = queue.pop_front() {
        count += 1;
        if count % 4096 == 0 {
            cancelled(cancel)?;
        }
        let (x, y) = ((i as usize % w) as isize, (i as usize / w) as isize);
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let j = index(x + dx, y + dy, w, h, periodic);
                if cue[j] > 0. && cue[j] >= low {
                    cue[j] = -cue[j];
                    queue.push_back(j as u32);
                }
            }
        }
    }
    for row in cue.chunks_exact_mut(w) {
        cancelled(cancel)?;
        for v in row {
            *v = if *v < 0. { (-*v) * strength } else { 0. };
        }
    }
    Ok(())
}
pub fn extract(
    colour: &Pixels,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    graph: &PatternGraph,
    settings: &LineSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<(Pixels, Pixels, BTreeMap<String, Arc<Pixels>>), String> {
    extract_with_modifier(
        colour,
        height,
        normal,
        graph,
        settings,
        &RegionModifier::default(),
        cancel,
    )
}
pub fn extract_with_modifier(
    colour: &Pixels,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    graph: &PatternGraph,
    settings: &LineSettings,
    default_modifier: &RegionModifier,
    cancel: &dyn Fn() -> bool,
) -> Result<(Pixels, Pixels, BTreeMap<String, Arc<Pixels>>), String> {
    extract_inner(
        colour,
        height,
        normal,
        graph,
        settings,
        default_modifier,
        false,
        None,
        cancel,
    )
}
pub(crate) fn extract_imported(
    colour: &Pixels,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    graph: &PatternGraph,
    settings: &LineSettings,
    default_modifier: &RegionModifier,
    cancel: &dyn Fn() -> bool,
) -> Result<(Pixels, Pixels, BTreeMap<String, Arc<Pixels>>), String> {
    extract_inner(
        colour,
        height,
        normal,
        graph,
        settings,
        default_modifier,
        true,
        None,
        cancel,
    )
}
pub(crate) fn feature(
    colour: &Pixels,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    graph: &PatternGraph,
    settings: &LineSettings,
    default_modifier: &RegionModifier,
    family: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<Pixels, String> {
    let mut s = settings.clone();
    s.retain_features = true;
    let (coverage, _, mut features) = extract_inner(
        colour,
        height,
        normal,
        graph,
        &s,
        default_modifier,
        false,
        Some(family),
        cancel,
    )?;
    Ok(features
        .remove(family)
        .map(|p| (*p).clone())
        .unwrap_or(coverage))
}
fn extract_inner(
    colour: &Pixels,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    graph: &PatternGraph,
    settings: &LineSettings,
    default_modifier: &RegionModifier,
    retain_normal: bool,
    only_family: Option<&str>,
    cancel: &dyn Fn() -> bool,
) -> Result<(Pixels, Pixels, BTreeMap<String, Arc<Pixels>>), String> {
    validate_image(colour, None)?;
    validate_graph(colour, graph)?;
    cancelled(cancel)?;
    validate_modifier(default_modifier)?;
    for (p, c) in [(height, 1), (normal, 3)] {
        if let Some(p) = p {
            validate_image(p, Some(c))?;
            if (p.width, p.height) != (colour.width, colour.height) {
                return Err("Line cue dimensions must match colour".into());
            }
            if p.data.iter().any(|v| !(0. ..=1.).contains(v)) {
                return Err("Line cues must be normalized".into());
            }
        }
    }
    if [
        settings.boundaries,
        settings.height,
        settings.normal,
        settings.convex,
        settings.concave,
        settings.painted,
        settings.threshold,
        settings.width,
        settings.detail,
        settings.opacity,
        settings.colour[0],
        settings.colour[1],
        settings.colour[2],
    ]
    .iter()
    .any(|v| !v.is_finite())
        || [
            settings.boundaries,
            settings.height,
            settings.normal,
            settings.convex,
            settings.concave,
            settings.painted,
        ]
        .iter()
        .any(|v| !(0. ..=4.).contains(v))
        || !(0. ..=1.).contains(&settings.opacity)
        || !(0. ..=1.).contains(&settings.threshold)
        || !(0. ..=32.).contains(&settings.width)
        || !(0. ..=4.).contains(&settings.detail)
        || settings.colour.iter().any(|v| !(0. ..=1.).contains(v))
    {
        return Err("Invalid line extraction settings".into());
    }
    let (w, h) = (colour.width, colour.height);
    let n = w * h;
    let mut coverage = vec![0f32; n];
    let mut features = BTreeMap::new();
    let structural: std::collections::BTreeSet<u32> = graph
        .regions
        .iter()
        .filter(|r| r.role == RegionRole::Structural)
        .map(|r| r.id)
        .collect();
    let mut weights = BTreeMap::new();
    for r in &graph.regions {
        let m = r.modifier.as_ref().or_else(|| {
            r.group
                .and_then(|id| graph.groups.iter().find(|g| g.id == id))
                .and_then(|g| g.modifier.as_ref())
        });
        if let Some(m) = m {
            validate_modifier(m)?;
            weights.insert(r.id, m.line_weight);
        }
    }
    let at = |x: isize, y: isize| index(x, y, w, h, graph.periodic);
    let boundary = |i: usize, j: usize| {
        graph.labels[i] != graph.labels[j]
            && (structural.contains(&graph.labels[i]) && structural.contains(&graph.labels[j])
                || structural.contains(&graph.labels[i]) && graph.labels[j] == 0
                || structural.contains(&graph.labels[j]) && graph.labels[i] == 0)
    };
    let bevels: BTreeMap<u32, f32> = graph
        .regions
        .iter()
        .map(|r| {
            let m = r.modifier.as_ref().or_else(|| {
                r.group
                    .and_then(|id| graph.groups.iter().find(|g| g.id == id))
                    .and_then(|g| g.modifier.as_ref())
            });
            (r.id, m.map(|m| m.bevel).unwrap_or(default_modifier.bevel))
        })
        .collect();
    let joint_distance = if settings.boundaries > 0.
        && ((height.is_some()
            && (settings.height > 0. || settings.convex > 0. || settings.concave > 0.))
            || (normal.is_some() && settings.normal > 0.))
    {
        let mut d = vec![f32::INFINITY; n];
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                let i = y * w + x;
                if boundary(i, at(x as isize + 1, y as isize))
                    || boundary(i, at(x as isize, y as isize + 1))
                {
                    d[i] = 0.;
                }
            }
        }
        for _ in 0..if graph.periodic { 2 } else { 1 } {
            for reverse in [false, true] {
                for row in 0..h {
                    cancelled(cancel)?;
                    let y = if reverse { h - 1 - row } else { row };
                    for col in 0..w {
                        let x = if reverse { w - 1 - col } else { col };
                        let i = y * w + x;
                        let step = if reverse { 1 } else { -1 };
                        d[i] = d[i]
                            .min(d[at(x as isize + step, y as isize)] + 1.)
                            .min(d[at(x as isize, y as isize + step)] + 1.);
                    }
                }
            }
        }
        Some(d)
    } else {
        None
    };
    let families = [
        ("boundaries", settings.boundaries),
        (
            "height",
            if height.is_some() {
                settings.height
            } else {
                0.
            },
        ),
        (
            "normal",
            if normal.is_some() {
                settings.normal
            } else {
                0.
            },
        ),
        (
            "convex",
            if height.is_some() {
                settings.convex
            } else {
                0.
            },
        ),
        (
            "concave",
            if height.is_some() {
                settings.concave
            } else {
                0.
            },
        ),
        ("painted", settings.painted),
    ];
    for (name, strength) in families {
        if strength <= 0. || only_family.is_some_and(|f| f != name) {
            continue;
        }
        let mut cue = vec![0f32; n];
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                let i = y * w + x;
                let (x, y) = (x as isize, y as isize);
                let [l, r, t, b] = [at(x - 1, y), at(x + 1, y), at(x, y - 1), at(x, y + 1)];
                cue[i] = match name {
                    // Place a categorical joint once, on its left/top side.
                    "boundaries" => {
                        if boundary(i, r) || boundary(i, b) {
                            1.
                        } else {
                            0.
                        }
                    }
                    "height" => {
                        let p = height.unwrap();
                        let fine = [p.data[r] - p.data[l], p.data[b] - p.data[t]];
                        let mut coarse = [0.; 2];
                        for (d, weight) in [(-1, 0.25), (0, 0.5), (1, 0.25)] {
                            coarse[0] +=
                                (p.data[at(x + 2, y + d)] - p.data[at(x - 2, y + d)]) * weight;
                            coarse[1] +=
                                (p.data[at(x + d, y + 2)] - p.data[at(x + d, y - 2)]) * weight;
                        }
                        let blend = 0.6 + settings.detail.min(1.) * 0.3;
                        let dx = fine[0] * blend + coarse[0] * (1. - blend);
                        let dy = fine[1] * blend + coarse[1] * (1. - blend);
                        (dx * dx + dy * dy).sqrt() * 8.
                    }
                    "normal" => {
                        let p = normal.unwrap();
                        let mut sum = 0.;
                        let blend = 0.6 + settings.detail.min(1.) * 0.3;
                        for c in 0..3 {
                            let mut coarse = [0.; 2];
                            for (d, weight) in [(-1, 0.25), (0, 0.5), (1, 0.25)] {
                                coarse[0] += (p.data[at(x + 2, y + d) * 3 + c]
                                    - p.data[at(x - 2, y + d) * 3 + c])
                                    * weight;
                                coarse[1] += (p.data[at(x + d, y + 2) * 3 + c]
                                    - p.data[at(x + d, y - 2) * 3 + c])
                                    * weight;
                            }
                            sum += ((p.data[r * 3 + c] - p.data[l * 3 + c]) * blend
                                + coarse[0] * (1. - blend))
                                .powi(2)
                                + ((p.data[b * 3 + c] - p.data[t * 3 + c]) * blend
                                    + coarse[1] * (1. - blend))
                                    .powi(2);
                        }
                        sum.sqrt()
                    }
                    "convex" | "concave" => {
                        let p = height.unwrap();
                        let fine = p.data[l] + p.data[r] + p.data[t] + p.data[b] - 4. * p.data[i];
                        let coarse = (p.data[at(x - 2, y)]
                            + p.data[at(x + 2, y)]
                            + p.data[at(x, y - 2)]
                            + p.data[at(x, y + 2)]
                            - 4. * p.data[i])
                            * 0.25;
                        let blend = 0.6 + settings.detail.min(1.) * 0.3;
                        let lap = fine * blend + coarse * (1. - blend);
                        if name == "convex" {
                            (-lap * 32.).max(0.)
                        } else {
                            (lap * 32.).max(0.)
                        }
                    }
                    "painted" => {
                        // Locally flow-aligned DoG: choose tangent perpendicular to the
                        // image gradient, smooth along it, then compare across its normal.
                        let dx = luma(colour, r) - luma(colour, l);
                        let dy = luma(colour, b) - luma(colour, t);
                        let len = (dx * dx + dy * dy).sqrt();
                        let (nx, ny) = if len > 1e-6 {
                            (dx / len, dy / len)
                        } else {
                            (1., 0.)
                        };
                        let (tx, ty) = (-ny, nx);
                        let mut dog = 0.;
                        for step in -2..=2 {
                            let px = x + (tx * step as f32).round() as isize;
                            let py = y + (ty * step as f32).round() as isize;
                            let center = luma(colour, at(px, py));
                            let radius = (1. + settings.detail).round() as isize;
                            let a = luma(
                                colour,
                                at(
                                    px + (nx * radius as f32).round() as isize,
                                    py + (ny * radius as f32).round() as isize,
                                ),
                            );
                            let b = luma(
                                colour,
                                at(
                                    px - (nx * radius as f32).round() as isize,
                                    py - (ny * radius as f32).round() as isize,
                                ),
                            );
                            dog += (center - (a + b) * 0.5).abs() * 0.2;
                        }
                        (dog * (4. + settings.detail * 2.)).tanh()
                    }
                    _ => 0.,
                };
                if name != "boundaries"
                    && name != "painted"
                    && joint_distance.as_ref().is_some_and(|d| {
                        d[i] <= bevels
                            .get(&graph.labels[i])
                            .copied()
                            .unwrap_or(default_modifier.bevel)
                            + 4.
                    })
                {
                    cue[i] = 0.;
                }
            }
        }
        // Link scale-coherent weak responses before thinning; thinning first can
        // disconnect the corner between a strong and a weak part of one stroke.
        hysteresis(
            &mut cue,
            w,
            h,
            graph.periodic,
            settings.threshold,
            strength,
            cancel,
        )?;
        // Thin gradient ridges before stroke width. Curvature and identity are
        // already center/ridge cues. Equal plateaus choose a single side.
        if name == "height" || name == "normal" {
            let raw = cue.clone();
            for y in 0..h {
                cancelled(cancel)?;
                for x in 0..w {
                    let i = y * w + x;
                    let (x, y) = (x as isize, y as isize);
                    let lr = (raw[at(x + 1, y)] - raw[at(x - 1, y)]).abs();
                    let tb = (raw[at(x, y + 1)] - raw[at(x, y - 1)]).abs();
                    let (a, b) = if lr >= tb {
                        (at(x - 1, y), at(x + 1, y))
                    } else {
                        (at(x, y - 1), at(x, y + 1))
                    };
                    if raw[i] < raw[a] || raw[i] <= raw[b] {
                        cue[i] = 0.;
                    }
                }
            }
        }
        for i in 0..n {
            cue[i] = cue[i].clamp(0., 1.);
            coverage[i] = coverage[i].max(cue[i]);
        }
        if settings.retain_features || (retain_normal && name == "normal") {
            features.insert(name.into(), Arc::new(Pixels::new(w, h, 1, cue)?));
        }
    }
    if only_family.is_some() {
        return Ok((
            Pixels::new(w, h, 1, coverage)?,
            Pixels::new(8, 8, 4, vec![0.; 256])?,
            features,
        ));
    }
    if settings.width <= 0. {
        coverage.fill(0.);
    } else {
        // Two separable coverage dilations give bounded scratch and cancellation.
        // Radius varies with the destination piece/group's line weight.
        let source = coverage;
        let mut horizontal = vec![0f32; n];
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                let i = y * w + x;
                let weight = weights
                    .get(&graph.labels[i])
                    .copied()
                    .unwrap_or(default_modifier.line_weight);
                if weight <= 0. {
                    continue;
                }
                let radius = settings.width * weight * 0.5;
                let r = (radius + 0.5).ceil() as isize;
                let mut v = 0f32;
                for dx in -r..=r {
                    let alpha = (radius + 0.5 - dx.unsigned_abs() as f32).clamp(0., 1.);
                    v = v.max(source[at(x as isize + dx, y as isize)] * alpha);
                }
                horizontal[i] = v;
            }
        }
        coverage = vec![0f32; n];
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                let i = y * w + x;
                let weight = weights
                    .get(&graph.labels[i])
                    .copied()
                    .unwrap_or(default_modifier.line_weight);
                if weight <= 0. {
                    continue;
                }
                let radius = settings.width * weight * 0.5;
                let r = (radius + 0.5).ceil() as isize;
                let mut v = 0f32;
                for dy in -r..=r {
                    let alpha = (radius + 0.5 - dy.unsigned_abs() as f32).clamp(0., 1.);
                    v = v.max(horizontal[at(x as isize, y as isize + dy)] * alpha);
                }
                coverage[i] = v * settings.opacity;
            }
        }
    }
    let mut ink = vec![0.; n * 4];
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let i = y * w + x;
            ink[i * 4..i * 4 + 3].copy_from_slice(&settings.colour);
            ink[i * 4 + 3] = coverage[i];
        }
    }
    Ok((
        Pixels::new(w, h, 1, coverage)?,
        Pixels::new(w, h, 4, ink)?,
        features,
    ))
}
