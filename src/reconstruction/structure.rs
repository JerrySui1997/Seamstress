//! Persistent joint paths, independent of interior colour regions.

use super::{AnalysisEvidence, AnalysisSettings, MaterialFamily, RegionRole, cancelled};

#[derive(Clone)]
struct Joint {
    // One cross-axis coordinate at every sample along the joint.
    points: Vec<f32>,
    strength: f32,
    coverage: f32,
}

struct Column {
    width: usize,
    eaves: Vec<Joint>,
    first_id: u32,
}

pub(super) struct Candidate {
    pub family: MaterialFamily,
    pub evidence: AnalysisEvidence,
    pub unresolved: bool,
    width: usize,
    height: usize,
    transposed: bool,
    joints: Vec<Joint>,
    columns: Vec<Column>,
}

fn interpolate(points: &[f32], t: f32) -> f32 {
    let t = t.clamp(0., (points.len() - 1) as f32);
    let a = t.floor() as usize;
    let b = (a + 1).min(points.len() - 1);
    points[a] + (points[b] - points[a]) * (t - a as f32)
}

impl Candidate {
    /// Lift the paths themselves. Interior colour cannot move or fragment a joint.
    pub fn label_at(&self, x: usize, y: usize, width: usize, height: usize) -> u32 {
        let mut x = (x as f32 + 0.5) * self.width as f32 / width as f32 - 0.5;
        let mut y = (y as f32 + 0.5) * self.height as f32 / height as f32 - 0.5;
        let across = if self.transposed {
            self.height
        } else {
            self.width
        };
        if self.transposed {
            std::mem::swap(&mut x, &mut y);
        }
        let col = self
            .joints
            .partition_point(|p| interpolate(&p.points, y) <= x);
        let left = if col == 0 {
            -0.5
        } else {
            interpolate(&self.joints[col - 1].points, y).clamp(-0.5, across as f32 - 0.5)
        };
        let right = if col == self.joints.len() {
            across as f32 - 0.5
        } else {
            interpolate(&self.joints[col].points, y).clamp(-0.5, across as f32 - 0.5)
        };
        let column = &self.columns[col];
        let u = ((x - left) / (right - left).max(1.) * (column.width - 1) as f32)
            .clamp(0., (column.width - 1) as f32);
        column.first_id
            + column
                .eaves
                .partition_point(|p| interpolate(&p.points, u) <= y) as u32
    }

    pub fn role(&self, id: u32) -> RegionRole {
        let column = self.columns.iter().rfind(|c| c.first_id <= id).unwrap();
        if self.unresolved || self.family != MaterialFamily::Wood && column.eaves.is_empty() {
            RegionRole::Unknown
        } else {
            RegionRole::Structural
        }
    }
}

/// Narrow dark joint evidence: the centre must be darker than BOTH local flanks.
/// A colour step, however strong, has no valley and supplies no joint evidence.
fn valleys(luminance: &[f32], w: usize, h: usize, periodic: bool) -> Vec<f32> {
    let mut result = vec![0.; w * h];
    for y in 0..h {
        for x in 0..w {
            let centre = luminance[y * w + x];
            let mut score = 0f32;
            for radius in [2usize, 4, 7, 11] {
                if radius < w && (periodic || x >= radius && x + radius < w) {
                    let a = luminance[y * w + (x + w - radius) % w];
                    let b = luminance[y * w + (x + radius) % w];
                    let contrast = (a.min(b) - centre).max(0.);
                    score = score.max(contrast);
                }
            }
            result[y * w + x] = score;
        }
    }
    result
}

/// Best bounded-slope path in a narrow corridor around a supported line.
struct TraceSupport {
    gap: usize,
    minimum: f32,
    required_coverage: f32,
}

fn trace(
    scores: &[f32],
    w: usize,
    h: usize,
    left: &[f32],
    right: &[f32],
    support: &TraceSupport,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<Joint>, String> {
    let TraceSupport {
        gap,
        minimum,
        required_coverage,
    } = *support;
    if h < 8 || w < gap * 2 + 1 {
        return Ok(None);
    }
    let bounds: Vec<_> = (0..h)
        .map(|y| {
            let a = (left[y] + gap as f32).ceil().max(1.) as usize;
            let b = (right[y] - gap as f32).floor().min((w - 2) as f32).max(0.) as usize;
            (a, b)
        })
        .collect();
    if bounds.iter().any(|(a, b)| a > b) {
        return Ok(None);
    }
    let mut previous = vec![f32::NEG_INFINITY; w];
    let mut current = previous.clone();
    let mut parent = vec![0i8; w * h];
    for x in bounds[0].0..=bounds[0].1 {
        previous[x] = scores[x].min(0.12);
    }
    for y in 1..h {
        cancelled(cancel)?;
        current.fill(f32::NEG_INFINITY);
        for x in bounds[y].0..=bounds[y].1 {
            let mut best = previous[x];
            let mut step = 0;
            for delta in [-2isize, -1, 1, 2] {
                let px = x as isize + delta;
                if px >= 0 && px < w as isize {
                    let value = previous[px as usize] - 0.005 * delta.unsigned_abs() as f32;
                    if value > best {
                        best = value;
                        step = delta as i8;
                    }
                }
            }
            current[x] = best + scores[y * w + x].min(0.12);
            parent[y * w + x] = step;
        }
        std::mem::swap(&mut current, &mut previous);
    }
    let mut x = (bounds[h - 1].0..=bounds[h - 1].1)
        .max_by(|a, b| previous[*a].total_cmp(&previous[*b]).then(b.cmp(a)))
        .unwrap();
    if !previous[x].is_finite() {
        return Ok(None);
    }
    let mut points = vec![0.; h];
    let mut strength = 0.;
    let mut support = [0usize; 8];
    let mut samples = [0usize; 8];
    for y in (0..h).rev() {
        points[y] = x as f32;
        let score = scores[y * w + x];
        strength += score.min(0.2);
        samples[y * 8 / h] += 1;
        if score >= minimum {
            support[y * 8 / h] += 1;
        }
        x = (x as isize + parent[y * w + x] as isize) as usize;
    }
    strength /= h as f32;
    let coverage = support.iter().sum::<usize>() as f32 / h as f32;
    // A short grain mark cannot become a full-height seam by extending it through
    // blank pixels. Require evidence distributed along the entire traced contour.
    if strength < minimum * 1.3
        || coverage < required_coverage
        || support
            .iter()
            .zip(samples)
            .any(|(n, total)| *n as f32 / (total as f32) < 0.5)
    {
        return Ok(None);
    }
    Ok(Some(Joint {
        points,
        strength,
        coverage,
    }))
}

fn paths(
    scores: &[f32],
    luminance: &[f32],
    w: usize,
    h: usize,
    minimum: f32,
    required_coverage: f32,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Joint>, String> {
    let gap = (w / 64).max(9);
    if w < gap * 2 + 1 || h < 8 {
        return Ok(vec![]);
    }
    // Bounded Hough-style line voting supplies corridors. Unrestricted paths can
    // hop between unrelated grain marks and incorrectly accumulate full coverage.
    let mut candidates = vec![];
    let corridor = (w as f32 / 80.).clamp(5., 14.);
    let vote_radius = (corridor * 0.8).ceil() as isize;
    for slope in [-0.16f32, -0.12, -0.08, -0.04, 0., 0.04, 0.08, 0.12, 0.16] {
        cancelled(cancel)?;
        for intercept in 3..w - 3 {
            let mut sum = 0.;
            let mut support = 0;
            let mut visible = 0;
            let mut blocks = [0usize; 8];
            let mut sizes = [0usize; 8];
            for y in 0..h {
                let x = intercept as isize + (slope * (y as f32 - h as f32 * 0.5)).round() as isize;
                let mut best = 0f32;
                if x < 1 || x >= w as isize - 1 {
                    continue;
                }
                visible += 1;
                for dx in -vote_radius..=vote_radius {
                    if x + dx >= 0 && x + dx < w as isize {
                        best = best.max(scores[y * w + (x + dx) as usize]);
                    }
                }
                sum += best.min(0.12);
                sizes[y * 8 / h] += 1;
                if best >= minimum {
                    support += 1;
                    blocks[y * 8 / h] += 1;
                }
            }
            if visible >= h / 2
                && support as f32 / visible as f32 >= required_coverage
                && blocks
                    .iter()
                    .zip(sizes)
                    .all(|(n, s)| s == 0 || *n as f32 / s as f32 >= 0.5)
            {
                candidates.push((sum / visible as f32, intercept, slope));
            }
        }
    }
    candidates.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    let mut result = vec![];
    let mut considered = vec![];
    for (_, intercept, slope) in candidates {
        cancelled(cancel)?;
        if result.len() >= 127 {
            break;
        }
        if considered
            .iter()
            .any(|(x, s): &(usize, f32)| x.abs_diff(intercept) < 4 && (*s - slope).abs() < 0.06)
        {
            continue;
        }
        considered.push((intercept, slope));
        if considered.len() > 256 {
            break;
        }
        let centre: Vec<_> = (0..h)
            .map(|y| intercept as f32 + slope * (y as f32 - h as f32 * 0.5))
            .collect();
        if result.iter().any(|p: &Joint| {
            (0..h)
                .filter(|&y| (p.points[y] - centre[y]).abs() < gap as f32)
                .count()
                > h / 3
        }) {
            continue;
        }
        let left: Vec<_> = centre.iter().map(|x| x - corridor - gap as f32).collect();
        let right: Vec<_> = centre.iter().map(|x| x + corridor + gap as f32).collect();
        let start = centre
            .iter()
            .position(|x| *x >= 1. && *x < w as f32 - 1.)
            .unwrap_or(h);
        let end = centre
            .iter()
            .rposition(|x| *x >= 1. && *x < w as f32 - 1.)
            .map_or(0, |y| y + 1);
        if end <= start || end - start < h / 2 {
            continue;
        }
        if let Some(mut path) = trace(
            &scores[start * w..end * w],
            w,
            end - start,
            &left[start..end],
            &right[start..end],
            &TraceSupport {
                gap,
                minimum,
                required_coverage,
            },
            cancel,
        )? {
            let first = path.points[0];
            let last = *path.points.last().unwrap();
            path.points.splice(
                0..0,
                (0..start).map(|y| first + slope * (y as f32 - start as f32)),
            );
            path.points
                .extend((end..h).map(|y| last + slope * (y as f32 - end as f32 + 1.)));
            if result.iter().all(|p: &Joint| {
                (0..h).all(|y| p.points[y] + gap as f32 <= path.points[y])
                    || (0..h).all(|y| path.points[y] + gap as f32 <= p.points[y])
            }) {
                result.push(path);
            }
        }
    }
    if let Some(reference) = result.iter().max_by(|a, b| {
        (a.strength * a.coverage.powi(8)).total_cmp(&(b.strength * b.coverage.powi(8)))
    }) {
        let relative_depth = |p: &Joint| {
            let mut values: Vec<_> = p
                .points
                .iter()
                .enumerate()
                .filter(|(_, x)| **x >= 0. && **x < w as f32)
                .map(|(y, x)| {
                    let i = y * w + *x as usize;
                    scores[i] / (luminance[i] + scores[i] + 0.05)
                })
                .collect();
            values.sort_unstable_by(f32::total_cmp);
            // Persistent occlusion must survive the weaker portions of a path;
            // a median can hide paint edges linked by long shallow grain marks.
            values[values.len() / 5]
        };
        let depth = relative_depth(reference);
        // Compare occlusion to each joint's OWN flanks, so legitimate joints on
        // brighter boards survive exposure changes. Shallow internal paint streaks
        // do not join the groove network merely because they are elongated.
        result.retain(|p| relative_depth(p) >= depth * 0.45);
    }
    result.sort_by(|a, b| a.points[0].total_cmp(&b.points[0]));
    Ok(result)
}

fn transpose(values: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut result = vec![0.; values.len()];
    for y in 0..h {
        for x in 0..w {
            result[x * h + y] = values[y * w + x];
        }
    }
    result
}

pub(super) fn infer(
    colours: &[[f32; 3]],
    w: usize,
    h: usize,
    settings: &AnalysisSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<Candidate>, String> {
    if !matches!(
        settings.family,
        MaterialFamily::Wood | MaterialFamily::Roof | MaterialFamily::Auto
    ) || !settings.seeds.is_empty()
        || !settings.guides.is_empty()
    {
        return Ok(None);
    }
    cancelled(cancel)?;
    let luminance: Vec<_> = colours.iter().map(|c| c[0]).collect();
    let minimum = (settings.edge_threshold * 0.14).clamp(0.012, 0.035);
    let vertical = paths(
        &valleys(&luminance, w, h, settings.periodic),
        &luminance,
        w,
        h,
        minimum,
        0.90,
        cancel,
    )?;
    let sideways = transpose(&luminance, w, h);
    let horizontal = paths(
        &valleys(&sideways, h, w, settings.periodic),
        &sideways,
        h,
        w,
        minimum,
        0.90,
        cancel,
    )?;
    let strength = |p: &[Joint]| {
        p.iter()
            .map(|j| j.strength * j.coverage.powi(8))
            .sum::<f32>()
            / p.len().max(1) as f32
    };
    let transposed = strength(&horizontal) > strength(&vertical);
    let (joints, lum, across, along) = if transposed {
        (horizontal, sideways, h, w)
    } else {
        (vertical, luminance, w, h)
    };
    if settings.family == MaterialFamily::Auto && joints.len() < 2 {
        return Ok(None);
    }
    let unresolved = joints.is_empty();
    let mut columns = vec![];
    let mut next_id = 1;
    let mut supported_columns = 0;
    for col in 0..=joints.len() {
        cancelled(cancel)?;
        let left = |y: usize| {
            if col == 0 {
                -0.5
            } else {
                joints[col - 1].points[y].clamp(-0.5, across as f32 - 0.5)
            }
        };
        let right = |y: usize| {
            if col == joints.len() {
                across as f32 - 0.5
            } else {
                joints[col].points[y].clamp(-0.5, across as f32 - 0.5)
            }
        };
        let visible_widths: Vec<_> = (0..along)
            .map(|y| right(y) - left(y))
            .filter(|v| *v >= 12.)
            .collect();
        let cw = (visible_widths.iter().sum::<f32>() / visible_widths.len().max(1) as f32)
            .round()
            .max(2.) as usize;
        let mut eaves = vec![];
        if !unresolved && settings.family != MaterialFamily::Wood && cw >= 12 {
            // Rectify each independently drifting column before tracing its own
            // transverse contours. Staggered courses never share a global row grid.
            let mut rectified = vec![0.; cw * along];
            for y in 0..along {
                for u in 0..cw {
                    let x = (left(y) + (u as f32 + 0.5) / cw as f32 * (right(y) - left(y)))
                        .clamp(0., (across - 1) as f32);
                    let a = x.floor() as usize;
                    let b = (a + 1).min(across - 1);
                    rectified[y * cw + u] = lum[y * across + a]
                        + (lum[y * across + b] - lum[y * across + a]) * (x - a as f32);
                }
            }
            let sideways = transpose(&rectified, cw, along);
            let scores = valleys(&sideways, along, cw, settings.periodic);
            // Column borders are themselves grooves. Ignore the outermost few
            // samples for acceptance rather than let them seed extra eave paths.
            let margin = (cw / 12).clamp(2, 6);
            let trimmed: Vec<_> = scores[margin * along..(cw - margin) * along].to_vec();
            let trimmed_lum: Vec<_> = sideways[margin * along..(cw - margin) * along].to_vec();
            eaves = paths(
                &trimmed,
                &trimmed_lum,
                along,
                cw - margin * 2,
                minimum,
                0.94,
                cancel,
            )?;
            for path in &mut eaves {
                let first = path.points[0];
                let last = *path.points.last().unwrap();
                path.points.splice(0..0, std::iter::repeat_n(first, margin));
                path.points.extend(std::iter::repeat_n(last, margin));
            }
            if !eaves.is_empty() {
                supported_columns += 1;
            }
        }
        columns.push(Column {
            width: cw,
            eaves,
            first_id: next_id,
        });
        next_id += columns.last().unwrap().eaves.len() as u32 + 1;
    }
    let family = if settings.family == MaterialFamily::Auto {
        if supported_columns * 2 >= columns.len() {
            MaterialFamily::Masonry
        } else {
            MaterialFamily::Wood
        }
    } else {
        settings.family
    };
    if family == MaterialFamily::Wood {
        for (i, col) in columns.iter_mut().enumerate() {
            col.eaves.clear();
            col.first_id = i as u32 + 1;
        }
    }
    let confidence = if unresolved {
        0.15
    } else {
        (joints.iter().map(|j| j.coverage).sum::<f32>() / joints.len() as f32 * 0.88).min(0.9)
    };
    let mut notes = vec![
        format!("CPU structural joint paths at {w}x{h}; continuous path geometry lifted to native dimensions without colour-centroid refinement"),
        format!("{} persistent longitudinal luminance valleys; {} columns with independent transverse contours; {:?} evidence-based family",joints.len(),supported_columns,family),
        "Joint support compares both local flanks in bounded line corridors, requires 90% longitudinal / 94% transverse coverage and consistent local relative groove depth; paint colour steps and requested counts do not create boundaries".into(),
        "Image-only contours are structural evidence, not semantic recognition; incomplete or visually ambiguous joints may require artist correction".into(),
    ];
    if joints
        .iter()
        .any(|j| j.points.iter().any(|x| *x < 0. || *x >= across as f32))
    {
        notes.push("A contour reaching the image cut is accepted only with a supported visible span of at least half the analysis extent; its bounded continuation outside the image does not create unseen pieces".into());
    }
    if settings.family == MaterialFamily::Auto && family == MaterialFamily::Masonry {
        notes.push("Auto retains a generic Masonry profile for a two-direction joint network; image geometry alone does not establish roof semantics".into());
    }
    if settings.periodic {
        notes.push("Periodic flank sampling and graph adjacency wrap; contours at the texture cut can remain unresolved, and opposite pieces are never merged merely for matching colour".into());
    }
    if unresolved {
        notes.push("No persistent joint network: one coherent unresolved surface, no elevated paint patches".into());
    }
    if family != MaterialFamily::Wood && supported_columns < columns.len() {
        notes.push(
            "Columns without supported eaves remain unresolved rather than inventing tile courses"
                .into(),
        );
    }
    if settings.expected_columns.is_some() || settings.expected_rows.is_some() {
        notes.push("Requested counts are advisory only; no forced grid".into());
    }
    let mut spacing = [None, None];
    if joints.len() >= 2 {
        let mean = joints
            .windows(2)
            .map(|p| {
                (0..along)
                    .map(|y| p[1].points[y] - p[0].points[y])
                    .sum::<f32>()
                    / along as f32
            })
            .sum::<f32>()
            / (joints.len() - 1) as f32;
        spacing[usize::from(transposed)] = Some(mean);
    }
    Ok(Some(Candidate {
        family,
        evidence: AnalysisEvidence {
            orientation: if transposed {
                0.
            } else {
                std::f32::consts::FRAC_PI_2
            },
            spacing,
            confidence,
            notes,
        },
        unresolved,
        width: w,
        height: h,
        transposed,
        joints,
        columns,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::{AnalysisSettings, MaterialFamily, analysis};
    use crate::pixels::Pixels;

    #[test]
    fn roof_columns_without_observed_eaves_expose_low_pixel_confidence() {
        let (w, h) = (144usize, 128usize);
        let mut data = vec![];
        for y in 0..h {
            for x in 0..w {
                let joint =
                    x.abs_diff(48) < 2 || x.abs_diff(96) < 2 || x < 46 && y.abs_diff(64) < 2;
                data.extend([if joint { 0.2 } else { 0.7 }; 3]);
            }
        }
        let image = Pixels::new(w, h, 3, data).unwrap();
        let graph = analysis::analyze(
            &image,
            &AnalysisSettings {
                family: MaterialFamily::Roof,
                periodic: false,
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(
            graph
                .regions
                .iter()
                .find(|r| r.id == graph.labels[32 * w + 120])
                .unwrap()
                .role,
            super::RegionRole::Unknown
        );
        assert!(
            graph.confidence[32 * w + 120] <= 0.3,
            "an unresolved column cannot have high pixel confidence"
        );
        assert!(
            graph.evidence.confidence <= 0.5,
            "aggregate evidence must account for the unresolved majority of the surface"
        );
    }

    #[test]
    fn joints_keep_local_contrast_when_neighbouring_boards_change_brightness() {
        let (w, h) = (160usize, 128usize);
        let mut data = vec![];
        for _y in 0..h {
            for x in 0..w {
                let mut v = if x < 80 { 0.8 } else { 0.5 };
                for (seam, dark) in [(40usize, 0.4), (80, 0.12), (120, 0.08)] {
                    if x.abs_diff(seam) < 2 {
                        v = dark;
                    }
                }
                data.extend([v; 3]);
            }
        }
        let image = Pixels::new(w, h, 3, data).unwrap();
        let g = analysis::analyze(
            &image,
            &AnalysisSettings {
                family: MaterialFamily::Wood,
                periodic: false,
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        let ids: std::collections::BTreeSet<_> = [20, 60, 100, 140]
            .iter()
            .map(|x| g.labels[64 * w + x])
            .collect();
        assert_eq!(
            ids.len(),
            4,
            "locally contrasted joints cannot be rejected merely for being brighter than another joint"
        );
    }

    #[test]
    fn narrow_curving_joints_own_whole_boards_across_paint() {
        let (w, h) = (160, 128);
        let mut data = vec![];
        for y in 0..h {
            let drift = 3. * (y as f32 * 0.025).sin();
            for x in 0..w {
                let seam = [40., 80., 120.]
                    .iter()
                    .any(|p| (x as f32 - p - drift).abs() < 1.5);
                let v = if seam {
                    0.28
                } else if (18..40).contains(&y) && x % 40 > 12 && x % 40 < 30 {
                    0.08
                } else {
                    0.65
                };
                data.extend([v; 3]);
            }
        }
        let image = Pixels::new(w, h, 3, data).unwrap();
        let g = analysis::analyze(
            &image,
            &AnalysisSettings {
                family: MaterialFamily::Wood,
                periodic: false,
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
        for x in [20, 60, 100, 140] {
            assert_eq!(
                g.labels[28 * w + x],
                g.labels[100 * w + x],
                "paint split a physical board"
            );
        }
        assert_eq!(g.regions.len(), 4);
    }
}
