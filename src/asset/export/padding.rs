//! Export-only UV coverage and exact nearest-texel dilation.
use super::super::{AssetProject, evaluator::EvaluatedSet};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaddingMode {
    #[default]
    Disabled,
    Dilate,
    Infinite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaddingSettings {
    pub mode: PaddingMode,
    pub width: u32,
}

impl Default for PaddingSettings {
    fn default() -> Self {
        Self {
            mode: PaddingMode::Disabled,
            width: 16,
        }
    }
}

impl PaddingSettings {
    pub fn validate(self) -> Result<(), String> {
        if self.width > 8192 {
            return Err("UV padding width must be 0–8192 texels".into());
        }
        Ok(())
    }
}

/// Coverage is geometry, never opacity: intentionally transparent painted UVs
/// must still be valid padding sources. Canonical mesh UV origin is lower-left.
pub fn uv_coverage(
    project: &AssetProject,
    set_id: u64,
    size: [u32; 2],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<bool>, String> {
    super::super::validate_resolution(size)?;
    let set = project.texture_set(set_id)?;
    let [w, h] = size.map(|v| v as usize);
    let mut covered = vec![false; w * h];
    let mut work = 0u64;
    let edge = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    for triangle in project
        .mesh
        .triangles
        .iter()
        .filter(|t| t.material == set.material)
    {
        if cancelled() {
            return Err("UV padding cancelled".into());
        }
        let points = triangle.vertices.map(|index| {
            project
                .mesh
                .vertices
                .get(index as usize)
                .map(|v| [v.uv[0] as f64 * w as f64, (1. - v.uv[1] as f64) * h as f64])
        });
        let [Some(a), Some(b), Some(c)] = points else {
            return Err("UV padding mesh has an invalid vertex index".into());
        };
        if [a, b, c].iter().flatten().any(|v| !v.is_finite()) {
            return Err("UV padding requires finite UV coordinates".into());
        }
        let area = edge(a, b, c);
        if area.abs() < 1e-12 {
            continue;
        }
        let minimum = [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])];
        let maximum = [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])];
        let left = minimum[0].floor().clamp(0., w as f64) as usize;
        let top = minimum[1].floor().clamp(0., h as f64) as usize;
        let right = maximum[0].ceil().clamp(0., w as f64) as usize;
        let bottom = maximum[1].ceil().clamp(0., h as f64) as usize;
        work = work.saturating_add((right - left) as u64 * (bottom - top) as u64);
        if work > 268_435_456 {
            return Err("UV padding raster work exceeds its bounded budget; reduce resolution or overlapping UV geometry".into());
        }
        let sign = area.signum();
        let tolerance = area.abs().max(1.) * 1e-10;
        for y in top..bottom {
            if cancelled() {
                return Err("UV padding cancelled".into());
            }
            for x in left..right {
                let p = [x as f64 + 0.5, y as f64 + 0.5];
                if edge(a, b, p) * sign >= -tolerance
                    && edge(b, c, p) * sign >= -tolerance
                    && edge(c, a, p) * sign >= -tolerance
                {
                    covered[y * w + x] = true;
                }
            }
        }
    }
    Ok(covered)
}

/// Two separable squared-distance passes, O(width*height). Equal distances use
/// the lowest row-major source index. The result needs no whole-image float map.
pub fn nearest_sources(
    size: [u32; 2],
    covered: &[bool],
    settings: PaddingSettings,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Option<u32>>, String> {
    super::super::validate_resolution(size)?;
    settings.validate()?;
    if cancelled() {
        return Err("UV padding cancelled".into());
    }
    let [w, h] = size.map(|v| v as usize);
    if covered.len() != w * h {
        return Err("UV padding coverage dimensions disagree".into());
    }
    let mut field = Vec::new();
    field
        .try_reserve_exact(w * h)
        .map_err(|_| "UV padding field allocation failed")?;
    field.extend(
        covered
            .iter()
            .enumerate()
            .map(|(i, v)| v.then_some(i as u32)),
    );
    if cancelled() {
        return Err("UV padding cancelled".into());
    }
    if settings.mode == PaddingMode::Disabled {
        return Ok(field);
    }
    for y in 0..h {
        if cancelled() {
            return Err("UV padding cancelled".into());
        }
        let mut left = None;
        for x in 0..w {
            let i = y * w + x;
            if covered[i] {
                left = Some(i as u32);
            } else {
                field[i] = left;
            }
        }
        let mut right = None;
        for x in (0..w).rev() {
            let i = y * w + x;
            if covered[i] {
                right = Some(i as u32);
            }
            if let Some(r) = right {
                let closer = field[i]
                    .is_none_or(|l| (r as usize % w).abs_diff(x) < (l as usize % w).abs_diff(x));
                if closer {
                    field[i] = Some(r);
                }
            }
        }
    }
    let mut sites = vec![None; h];
    let mut costs = vec![0.; h];
    let mut envelope = vec![0usize; h];
    let mut limits = vec![0f64; h + 1];
    for x in 0..w {
        if cancelled() {
            return Err("UV padding cancelled".into());
        }
        for y in 0..h {
            sites[y] = field[y * w + x];
            costs[y] = sites[y].map_or(f64::INFINITY, |i| {
                (i as usize % w).abs_diff(x).pow(2) as f64
            });
        }
        let Some(first) = sites.iter().position(Option::is_some) else {
            continue;
        };
        let mut k = 0;
        envelope[0] = first;
        limits[0] = f64::NEG_INFINITY;
        limits[1] = f64::INFINITY;
        for q in first + 1..h {
            if sites[q].is_none() {
                continue;
            }
            let mut crossing;
            loop {
                let p = envelope[k];
                crossing =
                    (costs[q] + (q * q) as f64 - costs[p] - (p * p) as f64) / (2. * (q - p) as f64);
                if crossing > limits[k] || k == 0 {
                    break;
                }
                k -= 1;
            }
            k += 1;
            envelope[k] = q;
            limits[k] = crossing;
            limits[k + 1] = f64::INFINITY;
        }
        let last = k;
        k = 0;
        for y in 0..h {
            while k < last && limits[k + 1] < (y as f64) {
                k += 1;
            }
            let row = envelope[k];
            let source = sites[row].expect("distance envelope stores covered rows") as usize;
            let dx = (source % w).abs_diff(x);
            let dy = (source / w).abs_diff(y);
            field[y * w + x] = if settings.mode == PaddingMode::Infinite
                || dx * dx + dy * dy <= settings.width as usize * settings.width as usize
            {
                Some(source as u32)
            } else {
                None
            };
        }
    }
    Ok(field)
}

/// Mutate only the export job's evaluation. Shared immutable maps use copy on
/// write. Rejected fields are validated before changing any channel.
pub fn apply_padding(
    set: &mut EvaluatedSet,
    field: &[Option<u32>],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let [w, h] = set.resolution.map(|v| v as usize);
    if field.len() != w * h {
        return Err("UV padding field dimensions disagree".into());
    }
    for (i, source) in field.iter().enumerate() {
        if i % 4096 == 0 && cancelled() {
            return Err("UV padding cancelled".into());
        }
        if let Some(j) = source
            && (*j as usize >= field.len() || field[*j as usize] != Some(*j))
        {
            return Err("UV padding field must reference original covered texels".into());
        }
    }
    for map in set.maps.values() {
        if map.width != w || map.height != h || map.channels != 4 || map.data.len() != w * h * 4 {
            return Err("UV padding needs aligned RGBA material maps".into());
        }
    }
    for map in set.maps.values_mut() {
        let map = Arc::make_mut(map);
        for y in 0..h {
            if cancelled() {
                return Err("UV padding cancelled".into());
            }
            for x in 0..w {
                let i = y * w + x;
                if let Some(j) = field[i]
                    && j as usize != i
                {
                    let offset = j as usize * 4;
                    let pixel = [
                        map.data[offset],
                        map.data[offset + 1],
                        map.data[offset + 2],
                        map.data[offset + 3],
                    ];
                    map.data[i * 4..i * 4 + 4].copy_from_slice(&pixel);
                }
            }
        }
    }
    Ok(())
}
