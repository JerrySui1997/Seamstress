//! Bounded CPU analysis: perceptual edges, marker-controlled priority watershed,
//! observed-boundary merging, and local full-resolution boundary refinement.
use super::*;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque},
    sync::Arc,
};

type Colour = [f32; 3];
fn perceptual(image: &Pixels, x: usize, y: usize) -> Colour {
    let i = (y * image.width + x) * image.channels;
    let rgb = if image.channels < 3 {
        [image.data[i]; 3]
    } else {
        [image.data[i], image.data[i + 1], image.data[i + 2]]
    };
    let [r, g, b] = rgb.map(|v| {
        let v = v.clamp(0., 1.);
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}
fn difference(a: Colour, b: Colour) -> f32 {
    ((a[0] - b[0]).powi(2) + 2. * (a[1] - b[1]).powi(2) + 2. * (a[2] - b[2]).powi(2)).sqrt()
}
fn index(x: isize, y: isize, w: usize, h: usize, periodic: bool) -> usize {
    let (x, y) = if periodic {
        (x.rem_euclid(w as isize), y.rem_euclid(h as isize))
    } else {
        (x.clamp(0, w as isize - 1), y.clamp(0, h as isize - 1))
    };
    y as usize * w + x as usize
}
fn neighbors(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let x = i % w;
    let y = i / w;
    [
        (x > 0).then(|| i - 1),
        (x + 1 < w).then(|| i + 1),
        (y > 0).then(|| i - w),
        (y + 1 < h).then(|| i + w),
    ]
    .into_iter()
    .flatten()
}

fn validate_settings(image: &Pixels, s: &AnalysisSettings) -> Result<(), String> {
    super::validate_settings(&ReconstructionSettings {
        analysis: s.clone(),
        ..Default::default()
    })?;
    let n = image
        .width
        .checked_mul(image.height)
        .filter(|n| *n > 0 && *n <= 40_000_000)
        .ok_or("Invalid image dimensions (maximum 40 million pixels)")?;
    if !(1..=4).contains(&image.channels)
        || n.checked_mul(image.channels) != Some(image.data.len())
        || image.data.iter().any(|v| !v.is_finite())
    {
        return Err("Malformed or non-finite analysis image".into());
    }
    let mut positions = BTreeMap::new();
    for seed in &s.seeds {
        if seed.id == 0
            || seed.id >= u32::MAX - 1
            || seed.x as usize >= image.width
            || seed.y as usize >= image.height
        {
            return Err("Seed has an invalid ID or coordinate".into());
        }
        if positions
            .insert((seed.x, seed.y), seed.id)
            .is_some_and(|id| id != seed.id)
        {
            return Err("Conflicting marker IDs at the same pixel".into());
        }
    }
    let mut total = 0;
    for guide in &s.guides {
        total += guide.points.len();
        if guide.points.len() < 2
            || guide.points.len() > 65536
            || total > 262144
            || !guide.radius.is_finite()
            || guide.radius < 0.
            || guide.radius > image.width.max(image.height) as f32
            || guide.points.iter().any(|p| {
                !p[0].is_finite()
                    || !p[1].is_finite()
                    || p[0] < 0.
                    || p[1] < 0.
                    || p[0] >= image.width as f32
                    || p[1] >= image.height as f32
            })
        {
            return Err("Boundary guide has invalid points or radius".into());
        }
    }
    Ok(())
}

fn bilateral(
    input: &[Colour],
    w: usize,
    h: usize,
    periodic: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Colour>, String> {
    let mut output = vec![[0.; 3]; input.len()];
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let centre = input[y * w + x];
            let mut sum = [0.; 3];
            let mut weight = 0.;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let c = input[index(x as isize + dx, y as isize + dy, w, h, periodic)];
                    let d = difference(c, centre);
                    let k = (-d * d / 0.008).exp() * if dx == 0 && dy == 0 { 1. } else { 0.6 };
                    for j in 0..3 {
                        sum[j] += c[j] * k;
                    }
                    weight += k;
                }
            }
            output[y * w + x] = sum.map(|v| v / weight);
        }
    }
    Ok(output)
}

fn observed_edges(colours: &[Colour], w: usize, h: usize, periodic: bool) -> (Vec<f32>, [f32; 3]) {
    let mut edges = vec![0.; w * h];
    let mut tensor = [0.; 3];
    for y in 0..h {
        for x in 0..w {
            let mut strength: f32 = 0.;
            for radius in [1, 2, 4] {
                let a = colours[index(x as isize - radius, y as isize, w, h, periodic)];
                let b = colours[index(x as isize + radius, y as isize, w, h, periodic)];
                let c = colours[index(x as isize, y as isize - radius, w, h, periodic)];
                let d = colours[index(x as isize, y as isize + radius, w, h, periodic)];
                strength =
                    strength.max(difference(a, b).max(difference(c, d)) / ((radius as f32).sqrt()));
                if radius == 1 {
                    for j in 0..3 {
                        let k = if j == 0 { 1. } else { 2. };
                        let gx = (b[j] - a[j]) * 0.5;
                        let gy = (d[j] - c[j]) * 0.5;
                        tensor[0] += gx * gx * k;
                        tensor[1] += gx * gy * k;
                        tensor[2] += gy * gy * k;
                    }
                }
            }
            edges[y * w + x] = strength;
        }
    }
    (edges, tensor)
}
fn guides(
    edges: &mut [f32],
    w: usize,
    h: usize,
    image: &Pixels,
    s: &AnalysisSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let sx = w as f32 / image.width as f32;
    let sy = h as f32 / image.height as f32;
    for guide in &s.guides {
        for pair in guide.points.windows(2) {
            cancelled(cancel)?;
            let a = [pair[0][0] * sx, pair[0][1] * sy];
            let b = [pair[1][0] * sx, pair[1][1] * sy];
            let radius = (guide.radius * sx.max(sy)).max(0.75);
            let l = (a[0].min(b[0]) - radius).floor().max(0.) as usize;
            let r = (a[0].max(b[0]) + radius).ceil().min((w - 1) as f32) as usize;
            let t = (a[1].min(b[1]) - radius).floor().max(0.) as usize;
            let bottom = (a[1].max(b[1]) + radius).ceil().min((h - 1) as f32) as usize;
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx * dx + dy * dy;
            for y in t..=bottom {
                for x in l..=r {
                    let u = if len > 0. {
                        (((x as f32 - a[0]) * dx + (y as f32 - a[1]) * dy) / len).clamp(0., 1.)
                    } else {
                        0.
                    };
                    if (x as f32 - a[0] - u * dx).powi(2) + (y as f32 - a[1] - u * dy).powi(2)
                        <= radius * radius
                    {
                        edges[y * w + x] = 4.;
                    }
                }
            }
        }
    }
    Ok(())
}
fn spacing(profile: &[f32], scale: f32) -> Option<f32> {
    if profile.len() < 12 {
        return None;
    }
    let mean = profile.iter().sum::<f32>() / profile.len() as f32;
    let energy = profile.iter().map(|v| (v - mean).powi(2)).sum::<f32>();
    if energy < 1e-7 {
        return None;
    }
    // A single broad edge has high short-lag autocorrelation too. Require three
    // distinct supported ridges before interpreting correlation as repetition.
    let peak = profile.iter().copied().fold(0., f32::max);
    let threshold = mean + (peak - mean) * 0.35;
    let mut ridges = 0;
    let mut active = false;
    for value in profile {
        if *value > threshold && !active {
            ridges += 1;
        }
        active = *value > threshold;
    }
    if ridges < 3 {
        return None;
    }
    let mut correlations = vec![0.; profile.len() / 3 + 1];
    for lag in 1..=profile.len() / 3 {
        let count = profile.len() - lag;
        let mut ab = 0.;
        let mut aa = 0.;
        let mut bb = 0.;
        for i in 0..count {
            let a = profile[i] - mean;
            let b = profile[i + lag] - mean;
            ab += a * b;
            aa += a * a;
            bb += b * b;
        }
        correlations[lag] = ab / (aa * bb).sqrt().max(1e-12);
    }
    let mut best = (0., 0usize);
    let mut valley = 1f32;
    for lag in 3..correlations.len() - 1 {
        let corr = correlations[lag];
        valley = valley.min(corr);
        if corr > 0.45
            && corr - valley > 0.12
            && corr >= correlations[lag - 1]
            && corr >= correlations[lag + 1]
            && corr > best.0 + 0.015
        {
            best = (corr, lag);
        }
    }
    (best.1 > 0).then_some(best.1 as f32 * scale)
}
fn evidence(
    edges: &[f32],
    tensor: [f32; 3],
    w: usize,
    h: usize,
    image: &Pixels,
    s: &AnalysisSettings,
) -> AnalysisEvidence {
    let [xx, xy, yy] = tensor;
    let coherence = ((xx - yy).powi(2) + 4. * xy * xy).sqrt() / (xx + yy).max(1e-9);
    let mut px = vec![0.; w];
    let mut py = vec![0.; h];
    for y in 0..h {
        for x in 0..w {
            let v = edges[y * w + x].min(1.);
            px[x] += v / h as f32;
            py[y] += v / w as f32;
        }
    }
    let spacing = [
        spacing(&px, image.width as f32 / w as f32),
        spacing(&py, image.height as f32 / h as f32),
    ];
    let support =
        edges.iter().filter(|v| **v > s.edge_threshold).count() as f32 / edges.len() as f32;
    let confidence = if support < 0.005 {
        0.15
    } else {
        (0.25 + coherence * 0.35 + spacing.iter().flatten().count() as f32 * 0.15).min(0.9)
    };
    let mut notes=vec![format!("CPU perceptual watershed at {w}x{h}; boundary refinement at source dimensions"),"Periodicity wraps filtering and adjacency; opposite edges are never automatically assigned a shared piece ID".into()];
    if s.expected_columns.is_some() || s.expected_rows.is_some() {
        notes.push("Requested course counts are advisory; only observed boundaries create pieces, no forced grid".into());
    }
    notes.push(if s.family==MaterialFamily::Auto{format!("Family suggestion uses directional coherence {:.2} and observed autocorrelation; it is not semantic recognition",coherence)}else{format!("Explicit {:?} family honored; course direction and spacing remain evidence, not imposed boundaries",s.family)});
    AnalysisEvidence {
        orientation: 0.5 * (2. * xy).atan2(xx - yy) + std::f32::consts::FRAC_PI_2,
        spacing,
        confidence,
        notes,
    }
}

fn markers(
    edges: &[f32],
    w: usize,
    h: usize,
    image: &Pixels,
    s: &AnalysisSettings,
    cancel: &dyn Fn() -> bool,
    evidence: &mut AnalysisEvidence,
) -> Result<(Vec<(usize, u32)>, BTreeSet<u32>), String> {
    let protected: BTreeSet<_> = s.seeds.iter().map(|v| v.id).collect();
    let mut result = Vec::new();
    let mut occupied = BTreeSet::new();
    for seed in &s.seeds {
        let x = (seed.x as usize * w / image.width).min(w - 1);
        let y = (seed.y as usize * h / image.height).min(h - 1);
        let i = y * w + x;
        if occupied.insert(i) {
            result.push((i, seed.id));
        }
    }
    // Explicit markers alone define the requested partition. Additional automatic
    // markers must not invent extra pieces in the user's marked material.
    if !result.is_empty() {
        return Ok((result, protected));
    }
    let mut seen = vec![false; w * h];
    let mut next = 1u32;
    for start in 0..w * h {
        if start % w == 0 {
            cancelled(cancel)?;
        }
        if seen[start] || edges[start] > s.edge_threshold {
            continue;
        }
        let mut queue = VecDeque::from([start]);
        seen[start] = true;
        let mut count = 0;
        let mut sx = 0usize;
        let mut sy = 0usize;
        let mut points = Vec::new();
        while let Some(i) = queue.pop_front() {
            count += 1;
            sx += i % w;
            sy += i / w;
            points.push(i);
            for j in neighbors(i, w, h) {
                if !seen[j] && edges[j] <= s.edge_threshold {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
        let min = (s.min_region_area as f64 * w as f64 * h as f64
            / (image.width as f64 * image.height as f64))
            .ceil()
            .max(1.) as usize;
        if count < min || result.len() >= 4096 {
            continue;
        }
        let cx = sx as f32 / count as f32;
        let cy = sy as f32 / count as f32;
        let chosen = points
            .into_iter()
            .min_by(|a, b| {
                let score = |i: usize| (i % w) as f32 - cx;
                let da = score(*a).powi(2) + ((*a / w) as f32 - cy).powi(2);
                let db = score(*b).powi(2) + ((*b / w) as f32 - cy).powi(2);
                da.total_cmp(&db).then(a.cmp(b))
            })
            .unwrap();
        result.push((chosen, next));
        next += 1;
    }
    if s.family != MaterialFamily::Continuous && s.guides.is_empty() {
        let components = result.len();
        let maxima = distance_markers(edges, w, h, s, image, evidence, cancel)?;
        if maxima.len() > result.len() {
            result = maxima
                .into_iter()
                .enumerate()
                .map(|(i, p)| (p, i as u32 + 1))
                .collect();
        }
        evidence.notes.push(format!(
            "Automatic low-gradient components {components}; accepted marker count {}",
            result.len()
        ));
    }
    if s.family == MaterialFamily::Continuous && s.guides.is_empty() {
        result.truncate(1);
    }
    if result.is_empty() {
        let i = edges
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1).then(a.0.cmp(&b.0)))
            .unwrap()
            .0;
        result.push((i, 1));
    }
    Ok((result, protected))
}

/// Incomplete painted contours often leave the low-gradient carpet connected.
/// Maxima of distance to observed strong edges still locate piece interiors.
/// Suppression is spatial only; it never manufactures a regular label grid.
fn distance_markers(
    edges: &[f32],
    w: usize,
    h: usize,
    s: &AnalysisSettings,
    image: &Pixels,
    evidence: &AnalysisEvidence,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<usize>, String> {
    if edges.iter().filter(|e| **e > s.edge_threshold).count() < w * h / 200
        || edges.iter().copied().fold(0., f32::max) < 0.015
    {
        return Ok(vec![]);
    }
    let mut d = vec![0u32; w * h];
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let i = y * w + x;
            d[i] = if edges[i] > s.edge_threshold {
                0
            } else {
                (x + 1).min(w - x).min(y + 1).min(h - y) as u32
            };
            if x > 0 {
                d[i] = d[i].min(d[i - 1] + 1);
            }
            if y > 0 {
                d[i] = d[i].min(d[i - w] + 1);
            }
        }
    }
    for y in (0..h).rev() {
        cancelled(cancel)?;
        for x in (0..w).rev() {
            let i = y * w + x;
            if x + 1 < w {
                d[i] = d[i].min(d[i + 1] + 1);
            }
            if y + 1 < h {
                d[i] = d[i].min(d[i + w] + 1);
            }
        }
    }
    let largest = d.iter().copied().max().unwrap_or(0) as f32;
    let area = s.min_region_area as f32 * w as f32 * h as f32 / (image.width * image.height) as f32;
    let minimum = (area.sqrt() * 0.55).max(largest * 0.22).max(2.);
    let mut candidates = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if (d[i] as f32) < minimum {
                continue;
            }
            let maximal = (-1..=1).all(|dy| {
                (-1..=1).all(|dx| d[i] >= d[index(x as isize + dx, y as isize + dy, w, h, false)])
            });
            if maximal {
                candidates.push(i);
            }
        }
    }
    candidates.sort_unstable_by(|a, b| d[*b].cmp(&d[*a]).then(a.cmp(b)));
    let course = |count: Option<u32>, observed: Option<f32>, size: usize, full: usize| -> f32 {
        match (count, observed) {
            (Some(count), Some(observed)) => {
                let requested = full as f32 / count as f32;
                if (requested * 0.6..=requested * 1.4).contains(&observed) {
                    size as f32 / count as f32 * 0.35
                } else {
                    0.
                }
            }
            _ => 0.,
        }
    };
    let hint = [
        course(s.expected_columns, evidence.spacing[0], w, image.width),
        course(s.expected_rows, evidence.spacing[1], h, image.height),
    ];
    let mut accepted = Vec::new();
    for i in candidates {
        if accepted.len() >= 4096 {
            break;
        }
        if accepted.len() % 64 == 0 {
            cancelled(cancel)?;
        }
        let separated = accepted.iter().all(|j: &usize| {
            let radius = (d[i].max(d[*j]) as f32 * 1.2).max(minimum);
            let dx = (i % w) as f32 - (*j % w) as f32;
            let dy = (i / w) as f32 - (*j / w) as f32;
            dx * dx / radius.max(hint[0]).powi(2) + dy * dy / radius.max(hint[1]).powi(2) >= 1.
        });
        if separated {
            accepted.push(i);
        }
    }
    Ok(accepted)
}

fn adaptive_threshold(edges: &[f32], requested: f32) -> f32 {
    if requested == 0. {
        return 0.;
    }
    let mut sorted = edges.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let p = sorted[(sorted.len() - 1) * 65 / 100];
    let high = sorted[(sorted.len() - 1) * 95 / 100];
    // Strongly separated boundaries already support the user's threshold.
    // Lowering it there would turn weaker painted variation into extra pieces.
    if high >= requested * 2. {
        return requested;
    }
    requested.min((p * 1.2).max(high * 0.18).max(0.008))
}
fn watershed(
    edges: &[f32],
    w: usize,
    h: usize,
    markers: &[(usize, u32)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u32>, String> {
    let n = w * h;
    let mut costs = vec![u32::MAX; n];
    let mut distances = vec![u32::MAX; n];
    let mut labels = vec![0; n];
    let mut fixed = vec![false; n];
    let mut heap = BinaryHeap::new();
    for (i, id) in markers {
        costs[*i] = 0;
        distances[*i] = 0;
        labels[*i] = *id;
        fixed[*i] = true;
        heap.push(Reverse((0u32, 0u32, *id, *i)));
    }
    let mut ticks = 0;
    while let Some(Reverse((cost, distance, id, i))) = heap.pop() {
        ticks += 1;
        if ticks % 4096 == 0 {
            cancelled(cancel)?;
        }
        if (cost, distance, id) != (costs[i], distances[i], labels[i]) {
            continue;
        }
        for j in neighbors(i, w, h) {
            if fixed[j] {
                continue;
            }
            let next = cost.max((edges[i].max(edges[j]) * 1_000_000.) as u32);
            let d = distance + 1;
            if (next, d, id) < (costs[j], distances[j], labels[j]) {
                costs[j] = next;
                distances[j] = d;
                labels[j] = id;
                heap.push(Reverse((next, d, id, j)));
            }
        }
    }
    Ok(labels)
}
fn merge_regions(
    labels: &mut [u32],
    edges: &[f32],
    w: usize,
    h: usize,
    s: &AnalysisSettings,
    image: &Pixels,
    protected: &BTreeSet<u32>,
) {
    let mut area: BTreeMap<u32, usize> = BTreeMap::new();
    let mut boundaries: BTreeMap<[u32; 2], (f32, usize)> = BTreeMap::new();
    for i in 0..labels.len() {
        *area.entry(labels[i]).or_default() += 1;
        for j in neighbors(i, w, h).filter(|j| *j > i) {
            let a = labels[i];
            let b = labels[j];
            if a != b {
                let entry = boundaries.entry([a.min(b), a.max(b)]).or_default();
                entry.0 += edges[i].max(edges[j]);
                entry.1 += 1;
            }
        }
    }
    let min = (s.min_region_area as f64 * w as f64 * h as f64
        / (image.width as f64 * image.height as f64))
        .ceil()
        .max(1.) as usize;
    let mut parents: BTreeMap<u32, u32> = area.keys().map(|id| (*id, *id)).collect();
    fn root(parents: &BTreeMap<u32, u32>, mut id: u32) -> u32 {
        while parents[&id] != id {
            id = parents[&id];
        }
        id
    }
    let mut ranked: Vec<_> = boundaries.into_iter().collect();
    ranked.sort_by(|a, b| {
        (a.1.0 / a.1.1 as f32)
            .total_cmp(&(b.1.0 / b.1.1 as f32))
            .then(a.0.cmp(&b.0))
    });
    for ([a, b], (sum, count)) in ranked {
        let a = root(&parents, a);
        let b = root(&parents, b);
        if a == b || protected.contains(&a) || protected.contains(&b) {
            continue;
        }
        let support = sum / count as f32;
        let small = area[&a].min(area[&b]) < min;
        if support < s.edge_threshold * 0.4 || small && support < s.edge_threshold {
            let (keep, remove) = if area[&a] >= area[&b] { (a, b) } else { (b, a) };
            parents.insert(remove, keep);
            *area.get_mut(&keep).unwrap() += area[&remove];
        }
    }
    for id in labels {
        *id = root(&parents, *id);
    }
}

pub fn analyze(
    image: &Pixels,
    settings: &AnalysisSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<PatternGraph, String> {
    cancelled(cancel)?;
    validate_settings(image, settings)?;
    let scale = (settings.analysis_limit as f64 / image.width.max(image.height) as f64).min(1.);
    let w = (image.width as f64 * scale).round().max(1.) as usize;
    let h = (image.height as f64 * scale).round().max(1.) as usize;
    let mut colours = vec![[0.; 3]; w * h];
    // Area averaging keeps every source pixel represented; no full-size solve or
    // auxiliary colour plane is allocated.
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let left = x * image.width / w;
            let right = ((x + 1) * image.width / w).max(left + 1);
            let top = y * image.height / h;
            let bottom = ((y + 1) * image.height / h).max(top + 1);
            let mut sum = [0.; 3];
            let mut count = 0.;
            for sy in top..bottom {
                for sx in left..right {
                    let c = perceptual(image, sx, sy);
                    for k in 0..3 {
                        sum[k] += c[k];
                    }
                    count += 1.;
                }
            }
            colours[y * w + x] = sum.map(|v| v / count);
        }
    }
    if let Some(mut candidate) = super::structure::infer(&colours, w, h, settings, cancel)? {
        if candidate.unresolved {
            let (edges, tensor) = observed_edges(&colours, w, h, settings.periodic);
            let observed = evidence(&edges, tensor, w, h, image, settings);
            candidate.evidence.spacing = observed.spacing;
            candidate.evidence.notes.push("Repetition of paint edges can supply spacing evidence without supporting physical joint IDs".into());
        } else {
            for (spacing, scale) in candidate.evidence.spacing.iter_mut().zip([
                image.width as f32 / w as f32,
                image.height as f32 / h as f32,
            ]) {
                *spacing = spacing.map(|v| v * scale);
            }
        }
        let mut labels = vec![0; image.width * image.height];
        for y in 0..image.height {
            cancelled(cancel)?;
            for x in 0..image.width {
                labels[y * image.width + x] = candidate.label_at(x, y, image.width, image.height);
            }
        }
        let mut graph = PatternGraph {
            width: image.width,
            height: image.height,
            family: candidate.family,
            periodic: settings.periodic,
            labels: Arc::new(labels),
            confidence: Arc::new(vec![
                candidate.evidence.confidence;
                image.width * image.height
            ]),
            regions: vec![],
            groups: vec![],
            adjacency: vec![],
            overlaps: vec![],
            next_id: 1,
            evidence: candidate.evidence.clone(),
        };
        super::graph::rebuild(&mut graph)?;
        let mut region_confidence = vec![0.15; graph.next_id as usize];
        for region in &mut graph.regions {
            region.role = candidate.role(region.id);
            region.confidence = if region.role == RegionRole::Unknown {
                0.15
            } else {
                graph.evidence.confidence
            };
            region_confidence[region.id as usize] = region.confidence;
            if region.role == RegionRole::Unknown {
                region.name = format!("Unresolved surface {}", region.id);
            }
        }
        let mut confidence_sum = 0f64;
        for (row, ids) in Arc::make_mut(&mut graph.confidence)
            .chunks_mut(image.width)
            .zip(graph.labels.chunks(image.width))
        {
            cancelled(cancel)?;
            for (confidence, id) in row.iter_mut().zip(ids) {
                *confidence = region_confidence[*id as usize];
                confidence_sum += *confidence as f64;
            }
        }
        graph.evidence.confidence = (confidence_sum / graph.labels.len() as f64) as f32;
        if graph.regions.iter().any(|r| r.role == RegionRole::Unknown) {
            graph.evidence.notes.push("Aggregate structural confidence is weighted by visible surface area; unresolved regions retain low 0.15 confidence".into());
        }
        cancelled(cancel)?;
        return Ok(graph);
    }
    let filtered = bilateral(&colours, w, h, settings.periodic, cancel)?;
    let (mut edges, tensor) = observed_edges(&filtered, w, h, settings.periodic);
    let mut working = settings.clone();
    if settings.family != MaterialFamily::Continuous {
        working.edge_threshold = adaptive_threshold(&edges, settings.edge_threshold);
    }
    let mut evidence = evidence(&edges, tensor, w, h, image, &working);
    evidence.notes.push(format!("Observed-edge adaptive threshold {:.5} (requested maximum {:.5}); distance-maxima markers support incomplete contours",working.edge_threshold,settings.edge_threshold));
    if settings.expected_columns.is_some() || settings.expected_rows.is_some() {
        evidence.notes.push("Course count hints influence marker suppression only where measured repetition agrees within 40%; blank or unsupported counts do not create grids".into());
    }
    guides(&mut edges, w, h, image, settings, cancel)?;
    let (markers, protected) = markers(&edges, w, h, image, &working, cancel, &mut evidence)?;
    let mut low = watershed(&edges, w, h, &markers, cancel)?;
    merge_regions(&mut low, &edges, w, h, &working, image, &protected);
    let mut representatives: BTreeMap<u32, (Colour, f32)> = BTreeMap::new();
    for (i, id) in low.iter().enumerate() {
        let weight = 1. / (1. + edges[i] * 20.);
        let entry = representatives.entry(*id).or_insert(([0.; 3], 0.));
        for k in 0..3 {
            entry.0[k] += colours[i][k] * weight;
        }
        entry.1 += weight;
    }
    for (sum, weight) in representatives.values_mut() {
        *sum = sum.map(|v| v / *weight);
    }
    let mut labels = vec![0; image.width * image.height];
    let mut confidence = vec![0.; labels.len()];
    for y in 0..image.height {
        cancelled(cancel)?;
        for x in 0..image.width {
            let cx = x * w / image.width;
            let cy = y * h / image.height;
            let coarse = cy * w + cx;
            let mut selected = low[coarse];
            let mut best = f32::INFINITY;
            let candidates = [
                (cx.saturating_sub(1), cy),
                (cx + 1, cy),
                (cx, cy.saturating_sub(1)),
                (cx, cy + 1),
            ];
            let boundary = candidates
                .iter()
                .any(|(nx, ny)| *nx < w && *ny < h && low[*ny * w + *nx] != selected);
            if boundary && settings.guides.is_empty() {
                let c = perceptual(image, x, y);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let nx = (cx as isize + dx).clamp(0, w as isize - 1) as usize;
                        let ny = (cy as isize + dy).clamp(0, h as isize - 1) as usize;
                        let j = ny * w + nx;
                        let spatial = ((x as f32 + 0.5) * w as f32 / image.width as f32
                            - (nx as f32 + 0.5))
                            .powi(2)
                            + ((y as f32 + 0.5) * h as f32 / image.height as f32
                                - (ny as f32 + 0.5))
                                .powi(2);
                        let score = difference(c, representatives[&low[j]].0) + 0.015 * spatial;
                        if score < best {
                            best = score;
                            selected = low[j];
                        }
                    }
                }
            }
            labels[y * image.width + x] = selected;
            confidence[y * image.width + x] = (1. - edges[coarse].min(1.) * 0.8).clamp(0.05, 0.95);
        }
    }
    for seed in &settings.seeds {
        let i = seed.y as usize * image.width + seed.x as usize;
        labels[i] = seed.id;
        confidence[i] = 1.;
    }
    let family = if settings.family != MaterialFamily::Auto {
        settings.family
    } else if evidence.confidence > 0.55 && evidence.spacing.iter().all(Option::is_some) {
        MaterialFamily::Masonry
    } else if evidence.confidence > 0.6 && evidence.spacing.iter().any(Option::is_some) {
        MaterialFamily::Wood
    } else {
        MaterialFamily::Continuous
    };
    if family == MaterialFamily::Continuous {
        evidence.notes.push("Continuous surface: colour variation alone is not interpreted as a separate elevated layer".into());
    }
    if settings.seeds.len() > markers.len() {
        evidence.notes.push("Some source markers share an analysis cell; their exact full-resolution marker pixels retain the supplied IDs".into());
    }
    let mut graph = PatternGraph {
        width: image.width,
        height: image.height,
        family,
        periodic: settings.periodic,
        labels: Arc::new(labels),
        confidence: Arc::new(confidence),
        regions: vec![],
        groups: vec![],
        adjacency: vec![],
        overlaps: vec![],
        next_id: 1,
        evidence,
    };
    super::graph::rebuild(&mut graph)?;
    if family == MaterialFamily::Continuous
        && settings.family == MaterialFamily::Auto
        && settings.seeds.is_empty()
    {
        let mut counts = BTreeMap::<u32, usize>::new();
        for id in graph.labels.iter() {
            *counts.entry(*id).or_default() += 1;
        }
        let structural = counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
            .map(|v| v.0);
        for region in &mut graph.regions {
            if Some(region.id) != structural {
                region.role = RegionRole::Appearance;
            }
        }
    }
    for r in &mut graph.regions {
        r.confidence = graph.evidence.confidence;
    }
    cancelled(cancel)?;
    Ok(graph)
}
