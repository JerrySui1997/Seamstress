//! Atomic graph authoring. Pixel edits use Arc::make_mut; metadata edits share planes.
use super::*;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn default_region(id: u32) -> Region {
    Region {
        id,
        name: format!("Piece {id}"),
        role: RegionRole::Structural,
        group: None,
        locked: false,
        confidence: 0.5,
        modifier: None,
    }
}

fn dimensions(g: &PatternGraph) -> Result<usize, String> {
    let n = g
        .width
        .checked_mul(g.height)
        .filter(|n| *n > 0 && *n <= 40_000_000)
        .ok_or("Invalid graph dimensions (maximum 40 million pixels)")?;
    if g.labels.len() != n || g.confidence.len() != n {
        return Err("Graph planes do not match its dimensions".into());
    }
    Ok(n)
}
fn adjacency(g: &PatternGraph) -> Vec<[u32; 2]> {
    let mut result = BTreeSet::new();
    for y in 0..g.height {
        for x in 0..g.width {
            let a = g.labels[y * g.width + x];
            for (nx, ny) in [
                (
                    if x + 1 < g.width {
                        x + 1
                    } else if g.periodic {
                        0
                    } else {
                        x
                    },
                    y,
                ),
                (
                    x,
                    if y + 1 < g.height {
                        y + 1
                    } else if g.periodic {
                        0
                    } else {
                        y
                    },
                ),
            ] {
                let b = g.labels[ny * g.width + nx];
                if a != 0 && b != 0 && a != b {
                    result.insert([a.min(b), a.max(b)]);
                }
            }
        }
    }
    result.into_iter().collect()
}

/// Validate serialized or edited graphs, including references and the overlap DAG.
pub fn validate(g: &PatternGraph) -> Result<(), String> {
    dimensions(g)?;
    if g.confidence
        .iter()
        .any(|c| !c.is_finite() || !(0. ..=1.).contains(c))
    {
        return Err("Invalid graph confidence".into());
    }
    let mut ids = BTreeSet::new();
    let mut groups = BTreeSet::new();
    for group in &g.groups {
        if group.id == 0 || !groups.insert(group.id) {
            return Err("Duplicate or zero group ID".into());
        }
        if group.name.len() > 4096 {
            return Err("Group name exceeds 4096 bytes".into());
        }
        if let Some(m) = &group.modifier {
            validate_modifier(m)?;
        }
    }
    for r in &g.regions {
        if r.id == 0 || groups.contains(&r.id) || !ids.insert(r.id) {
            return Err("Duplicate, zero, or colliding region ID".into());
        }
        if r.name.len() > 4096 || !r.confidence.is_finite() || !(0. ..=1.).contains(&r.confidence) {
            return Err("Invalid region metadata".into());
        }
        if r.group.is_some_and(|id| !groups.contains(&id)) {
            return Err("Region refers to an absent group".into());
        }
        if let Some(m) = &r.modifier {
            validate_modifier(m)?;
        }
    }
    let used: BTreeSet<_> = g.labels.iter().copied().filter(|id| *id != 0).collect();
    if used != ids {
        return Err("Region metadata and label IDs disagree".into());
    }
    let max_id = ids.iter().chain(groups.iter()).copied().max().unwrap_or(0);
    if g.next_id <= max_id || g.next_id == u32::MAX {
        return Err("next_id must exceed every allocated ID and leave allocation space".into());
    }
    if g.adjacency != adjacency(g) {
        return Err("Graph adjacency is inconsistent with label topology".into());
    }
    if !g.evidence.orientation.is_finite()
        || !g.evidence.confidence.is_finite()
        || !(0. ..=1.).contains(&g.evidence.confidence)
        || g.evidence
            .spacing
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || *v <= 0.)
    {
        return Err("Invalid analysis evidence".into());
    }
    let mut degree: BTreeMap<u32, usize> = ids.iter().map(|id| (*id, 0)).collect();
    let mut edges: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for o in &g.overlaps {
        if o.upper == o.lower
            || !ids.contains(&o.upper)
            || !ids.contains(&o.lower)
            || !o.height.is_finite()
            || !(0. ..=1.).contains(&o.height)
            || o.rect[0] >= o.rect[2]
            || o.rect[1] >= o.rect[3]
            || o.rect[2] as usize > g.width
            || o.rect[3] as usize > g.height
        {
            return Err("Invalid overlap references, rectangle, or height".into());
        }
        edges.entry(o.upper).or_default().push(o.lower);
        *degree.get_mut(&o.lower).unwrap() += 1;
    }
    let mut ready: Vec<u32> = degree
        .iter()
        .filter_map(|(id, n)| (*n == 0).then_some(*id))
        .collect();
    let mut visited = 0;
    while let Some(id) = ready.pop() {
        visited += 1;
        if let Some(next) = edges.get(&id) {
            for n in next {
                let d = degree.get_mut(n).unwrap();
                *d -= 1;
                if *d == 0 {
                    ready.push(*n);
                }
            }
        }
    }
    if visited != ids.len() {
        return Err("Overlap order contains a cycle".into());
    }
    Ok(())
}

/// Rebuild derived topology while keeping surviving region IDs and author metadata.
pub fn rebuild(g: &mut PatternGraph) -> Result<(), String> {
    dimensions(g)?;
    let mut candidate = g.clone();
    let ids: BTreeSet<_> = g.labels.iter().copied().filter(|id| *id != 0).collect();
    let old: BTreeMap<_, _> = g.regions.iter().map(|r| (r.id, r)).collect();
    if old.len() != g.regions.len() {
        return Err("Duplicate region IDs".into());
    }
    candidate.regions = ids
        .into_iter()
        .map(|id| {
            old.get(&id)
                .map(|r| (*r).clone())
                .unwrap_or_else(|| default_region(id))
        })
        .collect();
    candidate.adjacency = adjacency(&candidate);
    let max_id = candidate
        .regions
        .iter()
        .map(|r| r.id)
        .chain(candidate.groups.iter().map(|g| g.id))
        .max()
        .unwrap_or(0);
    candidate.next_id = g
        .next_id
        .max(max_id.checked_add(1).ok_or("Region ID space exhausted")?)
        .max(1);
    validate(&candidate)?;
    *g = candidate;
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Paint {
        id: u32,
        points: Vec<[f64; 2]>,
        radius: f64,
    },
    Split {
        id: u32,
        points: Vec<[f64; 2]>,
        radius: f64,
    },
    Merge {
        ids: Vec<u32>,
        target: u32,
    },
    Region {
        id: u32,
        name: Option<String>,
        role: Option<RegionRole>,
        group: Option<Value>,
        locked: Option<bool>,
        modifier: Option<Value>,
    },
    Group {
        id: Option<u32>,
        name: String,
        modifier: Option<Value>,
    },
    Overlap {
        upper: u32,
        lower: u32,
        rect: [u32; 4],
        height: f32,
    },
    RemoveOverlap {
        index: usize,
    },
}
fn allocate(g: &mut PatternGraph) -> Result<u32, String> {
    let id = g.next_id;
    g.next_id = id
        .checked_add(1)
        .filter(|v| *v < u32::MAX)
        .ok_or("Region ID space exhausted")?;
    Ok(id)
}
fn region(g: &PatternGraph, id: u32) -> Result<&Region, String> {
    g.regions
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| format!("Unknown region {id}"))
}
fn modifier(value: &Value) -> Result<Option<RegionModifier>, String> {
    if value.is_null() {
        Ok(None)
    } else {
        let m: RegionModifier = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        validate_modifier(&m)?;
        Ok(Some(m))
    }
}

fn brush(g: &PatternGraph, points: &[[f64; 2]], radius: f64) -> Result<Vec<usize>, String> {
    brush_cancellable(g, points, radius, &|| false)
}
fn brush_cancellable(
    g: &PatternGraph,
    points: &[[f64; 2]],
    radius: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<usize>, String> {
    if points.is_empty()
        || points.len() > 65536
        || !radius.is_finite()
        || radius < 0.
        || radius > g.width.max(g.height) as f64
        || points.iter().flatten().any(|v| !v.is_finite())
        || points
            .iter()
            .any(|p| p[0] < 0. || p[1] < 0. || p[0] >= g.width as f64 || p[1] >= g.height as f64)
    {
        return Err("Invalid brush points or radius".into());
    }
    let mut bounds = Vec::with_capacity(points.len());
    let mut work = 0u64;
    let (mut gl, mut gt, mut gr, mut gb) = (g.width, g.height, 0, 0);
    for i in 0..points.len().max(2) - 1 {
        let a = points[i.min(points.len() - 1)];
        let b = points[(i + 1).min(points.len() - 1)];
        let l = (a[0].min(b[0]) - radius).floor().max(0.) as usize;
        let r = (a[0].max(b[0]) + radius).ceil().min((g.width - 1) as f64) as usize;
        let t = (a[1].min(b[1]) - radius).floor().max(0.) as usize;
        let bottom = (a[1].max(b[1]) + radius).ceil().min((g.height - 1) as f64) as usize;
        work = work.saturating_add((r - l + 1) as u64 * (bottom - t + 1) as u64);
        if work > 80_000_000 {
            return Err("Brush raster work exceeds 80 million samples; use shorter strokes".into());
        }
        gl = gl.min(l);
        gt = gt.min(t);
        gr = gr.max(r);
        gb = gb.max(bottom);
        bounds.push([l, t, r, bottom]);
    }
    let bw = gr - gl + 1;
    let mut covered = vec![0u64; (bw * (gb - gt + 1)).div_ceil(64)];
    let mut pixels = Vec::new();
    // Treat points as a continuous polyline, including the one-point brush case.
    for i in 0..points.len().max(2) - 1 {
        let a = points[i.min(points.len() - 1)];
        let b = points[(i + 1).min(points.len() - 1)];
        let [l, t, r, bottom] = bounds[i];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let length = dx * dx + dy * dy;
        for y in t..=bottom {
            cancelled(cancel)?;
            for x in l..=r {
                let u = if length > 0. {
                    (((x as f64 - a[0]) * dx + (y as f64 - a[1]) * dy) / length).clamp(0., 1.)
                } else {
                    0.
                };
                let d = (x as f64 - a[0] - u * dx).powi(2) + (y as f64 - a[1] - u * dy).powi(2);
                if d <= radius * radius + 1e-8 {
                    let bit = (y - gt) * bw + x - gl;
                    let flag = 1u64 << (bit % 64);
                    if covered[bit / 64] & flag == 0 {
                        covered[bit / 64] |= flag;
                        pixels.push(y * g.width + x);
                    }
                }
            }
        }
        if pixels.len() > 40_000_000 {
            return Err("Brush exceeds image limit".into());
        }
    }
    Ok(pixels)
}

/// Supported JSON actions are strict tagged objects; validation is all-or-nothing.
pub fn edit(graph: &PatternGraph, action_value: &Value) -> Result<PatternGraph, String> {
    validate(graph)?;
    let action: Action = serde_json::from_value(action_value.clone())
        .map_err(|e| format!("Invalid graph action: {e}"))?;
    let mut g = graph.clone();
    match action {
        Action::Paint { id, points, radius } => apply_brush(&mut g, id, &points, radius, false)?,
        Action::Split { id, points, radius } => apply_brush(&mut g, id, &points, radius, true)?,
        Action::Merge { ids, target } => {
            if ids.len() < 2 || ids.len() > 65536 || !ids.contains(&target) {
                return Err("Merge needs at least two IDs including its target".into());
            }
            let selected: BTreeSet<_> = ids.iter().copied().collect();
            if selected.len() != ids.len() {
                return Err("Duplicate merge IDs".into());
            }
            for id in &selected {
                if region(&g, *id)?.locked {
                    return Err("Cannot merge a locked region".into());
                }
            }
            let labels = Arc::make_mut(&mut g.labels);
            for id in labels {
                if selected.contains(id) {
                    *id = target;
                }
            }
            for o in &mut g.overlaps {
                if selected.contains(&o.upper) {
                    o.upper = target;
                }
                if selected.contains(&o.lower) {
                    o.lower = target;
                }
            }
            g.overlaps.retain(|o| o.upper != o.lower);
        }
        Action::Region {
            id,
            name,
            role,
            group,
            locked,
            modifier: change,
        } => {
            let _ = (group, change);
            let r = g
                .regions
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or("Unknown region")?;
            if let Some(name) = name {
                r.name = name;
            }
            if let Some(role) = role {
                r.role = role;
            }
            if let Some(locked) = locked {
                r.locked = locked;
            }
            if let Some(value) = action_value.get("group") {
                r.group = if value.is_null() {
                    None
                } else {
                    Some(
                        serde_json::from_value(value.clone())
                            .map_err(|_| "group must be a u32 or null")?,
                    )
                };
            }
            if let Some(value) = action_value.get("modifier") {
                r.modifier = modifier(value)?;
            }
        }
        Action::Group {
            id,
            name,
            modifier: change,
        } => {
            let _ = change;
            let value = action_value.get("modifier").map(modifier).transpose()?;
            if let Some(id) = id {
                let item = g
                    .groups
                    .iter_mut()
                    .find(|v| v.id == id)
                    .ok_or("Unknown group")?;
                item.name = name;
                if let Some(m) = value {
                    item.modifier = m;
                }
            } else {
                let id = allocate(&mut g)?;
                g.groups.push(RegionGroup {
                    id,
                    name,
                    modifier: value.flatten(),
                });
            }
        }
        Action::Overlap {
            upper,
            lower,
            rect,
            height,
        } => g.overlaps.push(Overlap {
            upper,
            lower,
            rect,
            height,
        }),
        Action::RemoveOverlap { index } => {
            if index >= g.overlaps.len() {
                return Err("Overlap index out of range".into());
            }
            g.overlaps.remove(index);
        }
    }
    rebuild(&mut g)?;
    Ok(g)
}

/// Rasterize in the displayed repaired image, then map each covered pixel back
/// through ordered immutable-before repair provenance. Mapped islands stay
/// disconnected; translating control points and joining them would be incorrect.
pub fn edit_repaired(
    graph: &PatternGraph,
    repairs: &[Repair],
    action_value: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<PatternGraph, String> {
    cancelled(cancel)?;
    let action: Action = serde_json::from_value(action_value.clone())
        .map_err(|e| format!("Invalid graph action: {e}"))?;
    let (id, points, radius, split) = match action {
        Action::Paint { id, points, radius } => (id, points, radius, false),
        Action::Split { id, points, radius } => (id, points, radius, true),
        _ => return edit(graph, action_value),
    };
    if repairs.is_empty() {
        return edit(graph, action_value);
    }
    validate(graph)?;
    if split && id == 0 {
        return Err("Cannot split unknown background".into());
    }
    if id != 0 {
        region(graph, id)?;
    }
    if repairs.len() > 4096 {
        return Err("Repair count exceeds supported remapping limit".into());
    }
    let mut pixels = brush_cancellable(graph, &points, radius, cancel)?;
    let n = graph.width * graph.height;
    let mut provenance: Vec<u32> = (0..n as u32).collect();
    let mut before = vec![0u32; n];
    let locked: BTreeSet<_> = graph
        .regions
        .iter()
        .filter(|r| r.locked)
        .map(|r| r.id)
        .collect();
    for repair in repairs {
        cancelled(cancel)?;
        let [l, t, r, b] = repair.rect.map(|v| v as usize);
        if l >= r || t >= b || r > graph.width || b > graph.height {
            return Err("Repair rectangle is outside the source".into());
        }
        if let Some(selected) = repair.region {
            region(graph, selected)?;
        }
        before.copy_from_slice(&provenance);
        for y in t..b {
            cancelled(cancel)?;
            for x in l..r {
                let i = y * graph.width + x;
                let target_id = graph.labels[before[i] as usize];
                if repair.region.is_some_and(|selected| selected != target_id) {
                    continue;
                }
                if locked.contains(&target_id) {
                    return Err("Repair would overwrite a locked region".into());
                }
                let sx = x as i64 + repair.offset[0] as i64;
                let sy = y as i64 + repair.offset[1] as i64;
                let (sx, sy) = if graph.periodic {
                    (
                        sx.rem_euclid(graph.width as i64) as usize,
                        sy.rem_euclid(graph.height as i64) as usize,
                    )
                } else if sx < 0 || sy < 0 || sx >= graph.width as i64 || sy >= graph.height as i64
                {
                    return Err("Repair donor is outside non-periodic source".into());
                } else {
                    (sx as usize, sy as usize)
                };
                provenance[i] = before[sy * graph.width + sx];
            }
        }
    }
    cancelled(cancel)?;
    for pixel in &mut pixels {
        *pixel = provenance[*pixel] as usize;
    }
    pixels.sort_unstable();
    pixels.dedup();
    drop(before);
    drop(provenance);
    let mut result = graph.clone();
    apply_pixels(&mut result, id, pixels, split)?;
    cancelled(cancel)?;
    rebuild(&mut result)?;
    Ok(result)
}

fn apply_brush(
    g: &mut PatternGraph,
    id: u32,
    points: &[[f64; 2]],
    radius: f64,
    split: bool,
) -> Result<(), String> {
    if id == 0 && split {
        return Err("Cannot split unknown background".into());
    }
    if id != 0 {
        region(g, id)?;
    }
    let pixels = brush(g, points, radius)?;
    apply_pixels(g, id, pixels, split)
}

fn apply_pixels(
    g: &mut PatternGraph,
    id: u32,
    mut selected: Vec<usize>,
    split: bool,
) -> Result<(), String> {
    if id == 0 && split {
        return Err("Cannot split unknown background".into());
    }
    if id != 0 {
        region(g, id)?;
    }
    selected.retain(|i| {
        if split {
            g.labels[*i] == id
        } else {
            g.labels[*i] != id
        }
    });
    if selected.is_empty() {
        return Err("Brush has no editable pixels".into());
    }
    let locked: BTreeSet<_> = g
        .regions
        .iter()
        .filter(|r| r.locked)
        .map(|r| r.id)
        .collect();
    if locked.contains(&id) || selected.iter().any(|i| locked.contains(&g.labels[*i])) {
        return Err("Brush would modify a locked region".into());
    }
    let target = if split {
        if selected.len() == g.labels.iter().filter(|v| **v == id).count() {
            return Err("Split must leave some of the parent region".into());
        }
        let new_id = allocate(g)?;
        let mut child = region(g, id)?.clone();
        child.id = new_id;
        child.name = format!("{} split", child.name);
        g.regions.push(child);
        new_id
    } else {
        id
    };
    let labels = Arc::make_mut(&mut g.labels);
    for i in selected {
        labels[i] = target;
    }
    Ok(())
}
