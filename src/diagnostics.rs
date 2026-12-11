use crate::pixels::Pixels;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Issue {
    pub title: String,
    pub action: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub top_x: f32,
    pub bottom_x: f32,
    pub support: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub spacing_confidence: f32,
    pub top_pitch: Option<f32>,
    pub bottom_pitch: Option<f32>,
    pub edges: Vec<Edge>,
    pub proposed_corners: Option<[[f32; 2]; 4]>,
    pub issues: Vec<Issue>,
    pub automatic_warp_approved: bool,
}
fn gray(image: &Pixels) -> Vec<f32> {
    image
        .data
        .chunks_exact(image.channels)
        .map(|p| {
            let colours = if image.channels <= 2 {
                p[0]
            } else {
                (p[0] + p[1] + p[2]) / 3.
            };
            let alpha = if matches!(image.channels, 2 | 4) {
                p[image.channels - 1]
            } else {
                1.
            };
            colours * alpha
        })
        .collect()
}
fn blur(row: &[f32], sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.).ceil() as isize;
    let weights: Vec<f32> = (-radius..=radius)
        .map(|x| (-0.5 * (x as f32 / sigma).powi(2)).exp())
        .collect();
    let sum: f32 = weights.iter().sum();
    (0..row.len())
        .map(|x| {
            weights
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    row[(x as isize + i as isize - radius).clamp(0, row.len() as isize - 1)
                        as usize]
                        * w
                })
                .sum::<f32>()
                / sum
        })
        .collect()
}
fn percentile(values: &mut [f32], fraction: f32) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * fraction).round() as usize]
}
fn spacing(profile: &[f32], expected: Option<f32>) -> Option<(f32, f32)> {
    let mean = profile.iter().sum::<f32>() / profile.len() as f32;
    let p: Vec<f32> = profile.iter().map(|v| v - mean).collect();
    if p.iter().map(|v| v * v).sum::<f32>() < 1e-10 {
        return None;
    }
    let low = expected
        .map_or((p.len() / 40).max(8), |e| (e * 0.7) as usize)
        .max(3);
    let high = expected
        .map_or(p.len() / 3, |e| (e * 1.4) as usize)
        .min(p.len() / 3);
    if low > high {
        return None;
    }
    let scores: Vec<f32> = (low..=high)
        .map(|lag| {
            let mut dot = 0.;
            let mut aa = 0.;
            let mut bb = 0.;
            for i in lag..p.len() {
                dot += p[i] * p[i - lag];
                aa += p[i] * p[i];
                bb += p[i - lag] * p[i - lag];
            }
            dot / (aa * bb).sqrt().max(1e-10)
        })
        .collect();
    let mut index = (0..scores.len())
        .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
        .unwrap();
    if expected.is_none() {
        for i in 1..scores.len().saturating_sub(1) {
            if scores[i] >= scores[i - 1]
                && scores[i] > scores[i + 1]
                && scores[i] > scores[index] * 0.8
            {
                index = i;
                break;
            }
        }
    }
    Some(((low + index) as f32, scores[index].max(0.)))
}
fn observed_edges(ridge: &[f32], w: usize, h: usize, pitch: f32) -> Vec<Edge> {
    if h < 20 || w < 16 {
        return vec![];
    }
    let ys: Vec<usize> = (8..h - 8).step_by((h / 100).max(1)).collect();
    let mut references = vec![];
    for y in &ys {
        references.push(percentile(&mut ridge[y * w..(y + 1) * w].to_vec(), 0.7));
    }
    let mut candidates = vec![];
    for k in 0..128 {
        let shift = h as f32 * (-0.2 + 0.6 * k as f32 / 127.);
        for x in 5..w - 5 {
            let mut sum = 0.;
            let mut support = 0;
            let mut valid = 0;
            for (i, y) in ys.iter().enumerate() {
                let xx = x as f32 + shift * (*y as f32) / (h - 1) as f32;
                if xx < 3. || xx > (w - 4) as f32 {
                    continue;
                }
                valid += 1;
                let v = ridge[y * w + xx.round() as usize];
                sum += v;
                if v > references[i] {
                    support += 1;
                }
            }
            if valid as f32 >= ys.len() as f32 * 0.98 && support as f32 / ys.len() as f32 > 0.55 {
                candidates.push((
                    sum / ys.len() as f32,
                    x as f32,
                    shift,
                    support as f32 / ys.len() as f32,
                ));
            }
        }
    }
    candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let best = candidates.first().map_or(0., |p| p.0);
    let mut selected: Vec<Edge> = vec![];
    for (score, x, shift, support) in candidates {
        if score < best * 0.48 || score < 1e-6 {
            break;
        }
        if selected.iter().any(|e| {
            ((x + shift * 0.5) - (e.top_x + e.bottom_x) * 0.5).abs() < pitch * 0.55
                || (x - e.top_x) * (x + shift - e.bottom_x) <= 0.
        }) {
            continue;
        }
        selected.push(Edge {
            top_x: x,
            bottom_x: x + shift,
            support,
        });
        if selected.len() >= 40 {
            break;
        }
    }
    selected.sort_unstable_by(|a, b| a.top_x.total_cmp(&b.top_x));
    selected
}
pub fn analyze(image: &Pixels, columns: Option<u32>) -> Result<Report, String> {
    if columns.is_some_and(|v| !(3..=40).contains(&v)) {
        return Err("Approximate source columns must be 3–40".into());
    }
    let factor = (512.0 / image.width.max(image.height) as f32).min(1.);
    let small = if factor < 1. {
        image.resize(
            (image.width as f32 * factor).round().max(8.) as usize,
            (image.height as f32 * factor).round().max(8.) as usize,
            crate::pixels::MapKind::Data,
        )?
    } else {
        image.clone()
    };
    let (w, h) = (small.width, small.height);
    let g = gray(&small);
    let mut differences = vec![];
    for y in 0..h {
        for x in 0..w {
            if x + 1 < w {
                differences.push((g[y * w + x + 1] - g[y * w + x]).abs());
            }
            if y + 1 < h {
                differences.push((g[(y + 1) * w + x] - g[y * w + x]).abs());
            }
        }
    }
    let reference = percentile(&mut differences, 0.9).max(0.015);
    let dx = (0..h)
        .map(|y| (g[y * w] - g[y * w + w - 1]).abs())
        .sum::<f32>()
        / h as f32;
    let dy = (0..w)
        .map(|x| (g[x] - g[(h - 1) * w + x]).abs())
        .sum::<f32>()
        / w as f32;
    let mut issues = vec![];
    if dx.max(dy) > reference * 1.5 {
        issues.push(Issue{title:"Boundary discrepancy: unusually large colour steps".into(),action:"Check feature phase and neighbouring shapes before colour correction. A low pixel difference is not proof of a valid structural join.".into()});
    }
    let mut ridge = vec![0.; w * h];
    for y in 0..h {
        let row = &g[y * w..(y + 1) * w];
        let broad = blur(row, (w as f32 / 125.).max(2.));
        let signal: Vec<f32> = broad
            .iter()
            .zip(row)
            .map(|(a, b)| (a - b).max(0.))
            .collect();
        ridge[y * w..(y + 1) * w].copy_from_slice(&blur(&signal, 1.8));
    }
    let mut bands = vec![];
    let half = (h as f32 * 0.065).max(8.) as usize;
    for band in 0..9 {
        let y = (h as f32 * (0.08 + 0.84 * band as f32 / 8.)) as usize;
        let lo = y.saturating_sub(half);
        let hi = (y + half + 1).min(h);
        let mut p = vec![0.; w];
        for row in lo..hi {
            for x in 0..w {
                p[x] += ridge[row * w + x] / (hi - lo) as f32;
            }
        }
        if let Some((pitch, confidence)) = spacing(&p, columns.map(|v| w as f32 / v as f32)) {
            bands.push((y as f32, pitch, confidence));
        }
    }
    let mut report = Report {
        spacing_confidence: 0.,
        top_pitch: None,
        bottom_pitch: None,
        edges: vec![],
        proposed_corners: None,
        issues,
        automatic_warp_approved: false,
    };
    if bands.len() >= 5 {
        let n = bands.len() as f32;
        let my = bands.iter().map(|v| v.0).sum::<f32>() / n;
        let mp = bands.iter().map(|v| v.1).sum::<f32>() / n;
        let slope = bands.iter().map(|v| (v.0 - my) * (v.1 - mp)).sum::<f32>()
            / bands
                .iter()
                .map(|v| (v.0 - my).powi(2))
                .sum::<f32>()
                .max(1e-8);
        let top = mp - slope * my;
        let bottom = mp + slope * ((h - 1) as f32 - my);
        let residual = (bands
            .iter()
            .map(|v| (v.1 - (mp + slope * (v.0 - my))).powi(2))
            .sum::<f32>()
            / n)
            .sqrt()
            / mp.max(1.);
        report.spacing_confidence =
            bands.iter().map(|v| v.2).sum::<f32>() / n * (-residual * 8.).exp();
        if report.spacing_confidence > 0.25 {
            let sx = (image.width - 1) as f32 / (w - 1) as f32;
            report.top_pitch = Some(top * sx);
            report.bottom_pitch = Some(bottom * sx);
            report.edges = observed_edges(&ridge, w, h, mp)
                .into_iter()
                .map(|e| Edge {
                    top_x: e.top_x * sx,
                    bottom_x: e.bottom_x * sx,
                    support: e.support,
                })
                .collect();
            if (bottom / top).ln().abs() > 0.06 {
                report.issues.push(Issue{title:format!("Repeat spacing changes: {:.1} to {:.1} pixels",top*sx,bottom*sx),action:"Test one coherent perspective correction before local warps. Confirm that the measured edges represent the same joints.".into()});
            }
            if report.edges.len() >= 4 {
                let first = &report.edges[0];
                let last = report.edges.last().unwrap();
                report.proposed_corners = Some([
                    [first.top_x, 0.],
                    [last.top_x, 0.],
                    [last.bottom_x, (image.height - 1) as f32],
                    [first.bottom_x, (image.height - 1) as f32],
                ]);
            }
            report.issues.push(Issue{title:"Transverse course correspondence is unverified".into(),action:"Observed dark edges are candidates. Verify actual joint identities, top/bottom course phase and four-way corners. Crop proposals are optional.".into()});
        }
    }
    if report.spacing_confidence <= 0.25 {
        report.issues.push(Issue{title:"Repeated construction was not identified reliably".into(),action:"This can be appropriate for irregular paint or plaster. Do not invent a grid; use manual correspondence only when real construction supports it.".into()});
    }
    Ok(report)
}
