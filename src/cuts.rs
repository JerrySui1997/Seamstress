use crate::{
    document::{Axes, Emphasis},
    pixels::{MapKind, Pixels},
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CutStep {
    pub axis: Axes,
    pub width: usize,
    pub height: usize,
    pub overlap: usize,
    pub feather: usize,
    pub path: Vec<usize>,
}
fn dimensions(image: &Pixels, axis: Axes) -> (usize, usize) {
    if axis == Axes::Y {
        (image.height, image.width)
    } else {
        (image.width, image.height)
    }
}
fn pixel(image: &Pixels, x: usize, y: usize, axis: Axes) -> &[f32] {
    if axis == Axes::Y {
        image.pixel(y, x)
    } else {
        image.pixel(x, y)
    }
}
fn feature(image: &Pixels, x: usize, y: usize, axis: Axes) -> Vec<f32> {
    let p = pixel(image, x, y, axis);
    let alpha = matches!(image.channels, 2 | 4);
    p.iter()
        .enumerate()
        .map(|(c, v)| {
            if alpha && c + 1 < image.channels {
                v * p[image.channels - 1]
            } else {
                *v
            }
        })
        .collect()
}
fn error(image: &Pixels, x: usize, y: usize, offset: usize, axis: Axes, gradient: f32) -> f32 {
    let (w, h) = dimensions(image, axis);
    let x2 = x + w - offset;
    let a = feature(image, x, y, axis);
    let b = feature(image, x2, y, axis);
    let ax = feature(image, (x + 1) % w, y, axis);
    let bx = feature(image, (x2 + 1) % w, y, axis);
    let ay = feature(image, x, (y + 1) % h, axis);
    let by = feature(image, x2, (y + 1) % h, axis);
    (0..image.channels)
        .map(|c| {
            (a[c] - b[c]).powi(2)
                + gradient * ((ax[c] - a[c]) - (bx[c] - b[c])).powi(2)
                + gradient * ((ay[c] - a[c]) - (by[c] - b[c])).powi(2)
        })
        .sum::<f32>()
        / image.channels as f32
}
fn choose_overlap(
    image: &Pixels,
    axis: Axes,
    gradient: f32,
    feather: usize,
) -> Result<usize, String> {
    let (w, h) = dimensions(image, axis);
    let lo = ((w as f32 * 0.08).round() as usize)
        .max(3)
        .max(feather * 2 + 1);
    let hi = ((w as f32 * 0.4).round() as usize).min((w - 1) / 2);
    if lo > hi {
        return Err("Image is too small for this feather width".into());
    }
    let stride = (w / 180).max(1);
    let score = |o: usize| {
        let mut sum = 0.;
        let mut n = 0;
        for y in (0..h).step_by((h / 64).max(1)) {
            for x in (0..o).step_by((o / 64).max(1)) {
                sum += error(image, x, y, o, axis, gradient);
                n += 1;
            }
        }
        sum / n as f32 + o as f32 / w as f32 * 1e-5
    };
    let coarse = (lo..=hi)
        .step_by(stride)
        .min_by(|a, b| score(*a).total_cmp(&score(*b)))
        .unwrap();
    Ok(
        (coarse.saturating_sub(stride).max(lo)..=(coarse + stride).min(hi))
            .min_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap(),
    )
}

fn closed_path(cost: &[f32], width: usize, height: usize) -> Vec<usize> {
    if width == 1 {
        return vec![0; height];
    }
    let mut best = f32::INFINITY;
    let mut best_path = vec![width / 2; height];
    let starts = (0..24.min(width)).map(|i| i * (width - 1) / (24.min(width) - 1));
    for start in starts {
        let mut previous = vec![f32::INFINITY; width];
        previous[start] = cost[start];
        let mut parents = vec![0i8; width * height];
        for y in 1..height {
            let mut next = vec![0.; width];
            for x in 0..width {
                let mut px = x;
                let mut value = previous[x];
                if x > 0 && previous[x - 1] < value {
                    px = x - 1;
                    value = previous[x - 1];
                }
                if x + 1 < width && previous[x + 1] < value {
                    px = x + 1;
                    value = previous[x + 1];
                }
                parents[y * width + x] = (px as isize - x as isize) as i8;
                next[x] = value + cost[y * width + x];
            }
            previous = next;
        }
        if previous[start] < best {
            best = previous[start];
            let mut p = vec![0; height];
            p[height - 1] = start;
            for y in (1..height).rev() {
                p[y - 1] = (p[y] as isize + parents[y * width + p[y]] as isize) as usize;
            }
            best_path = p;
        }
    }
    best_path
}

pub fn apply(
    image: &Pixels,
    overlap: [Option<u32>; 2],
    axes: Axes,
    emphasis: Emphasis,
    feather: u32,
) -> Result<(Pixels, Vec<CutStep>), String> {
    apply_protected(image, overlap, axes, emphasis, feather, None)
}
pub fn apply_protected(
    image: &Pixels,
    overlap: [Option<u32>; 2],
    axes: Axes,
    emphasis: Emphasis,
    feather: u32,
    mask: Option<&Pixels>,
) -> Result<(Pixels, Vec<CutStep>), String> {
    if mask.is_some_and(|m| m.width != image.width || m.height != image.height) {
        return Err("Protection mask must match this cut layer's input dimensions. Align first, then author the mask.".into());
    }
    let mut mask = mask.cloned();
    if feather > 8 {
        return Err("Cut feather must be 0–8 pixels".into());
    }
    let feather = feather as usize;
    let gradient = match emphasis {
        Emphasis::Painted => 1.5,
        Emphasis::Structured => 4.,
        Emphasis::Directional => 2.5,
    };
    let mut out = image.clone();
    let mut steps = vec![];
    for axis in [Axes::X, Axes::Y] {
        if axes != Axes::Both && axes != axis {
            continue;
        }
        let (w, h) = dimensions(&out, axis);
        let o = if let Some(o) = overlap[usize::from(axis == Axes::Y)] {
            o as usize
        } else {
            choose_overlap(&out, axis, gradient, feather)?
        };
        if o < 3 || o * 2 >= w || feather * 2 >= o || w - o < 8 {
            return Err(
                "Overlap must be 3 pixels or more, below half the image size; feather must fit"
                    .into(),
            );
        }
        if let Some(mask) = &mask {
            for y in 0..h {
                for x in (0..o).chain(w - o..w) {
                    let p = pixel(mask, x, y, axis);
                    let alpha = if matches!(mask.channels, 2 | 4) {
                        p[mask.channels - 1]
                    } else {
                        1.
                    };
                    if p[0] * alpha > 0.5 {
                        return Err("Protected pixels intersect an overlap/cropped strip. Reduce overlap or use a different region.".into());
                    }
                }
            }
        }
        let lo = 1.max(feather);
        let hi = (o - 2).min(o - 1 - feather);
        let search_width = (hi - lo + 1).min(160);
        let search_height = h.min(768);
        let mut cost = Vec::with_capacity(search_width * search_height);
        for y in 0..search_height {
            for x in 0..search_width {
                let nx = lo + x * (hi - lo) / search_width.saturating_sub(1).max(1);
                let ny = y * (h - 1) / search_height.saturating_sub(1).max(1);
                cost.push(error(&out, nx, ny, o, axis, gradient));
            }
        }
        let path = closed_path(&cost, search_width, search_height);
        let native_path = (0..h)
            .map(|y| {
                let yy = y as f32 * (search_height - 1) as f32 / (h - 1) as f32;
                let iy = yy.floor() as usize;
                let fy = yy - iy as f32;
                let px =
                    path[iy] as f32 * (1. - fy) + path[(iy + 1).min(search_height - 1)] as f32 * fy;
                lo + (px * (hi - lo) as f32 / search_width.saturating_sub(1).max(1) as f32).round()
                    as usize
            })
            .collect();
        let step = CutStep {
            axis,
            width: out.width,
            height: out.height,
            overlap: o,
            feather,
            path: native_path,
        };
        out = replay(&out, std::slice::from_ref(&step), MapKind::Colour)?;
        if let Some(current) = &mask {
            mask = Some(current.crop([0, 0, out.width as u32, out.height as u32])?);
        }
        steps.push(step);
    }
    Ok((out, steps))
}

pub fn replay(image: &Pixels, steps: &[CutStep], kind: MapKind) -> Result<Pixels, String> {
    if kind == MapKind::Normal && image.channels != 3 {
        return Err("Tangent normals need three channels".into());
    }
    let mut out = image.clone();
    for step in steps {
        let (w, h) = dimensions(&out, step.axis);
        let o = step.overlap;
        let f = step.feather;
        if step.axis == Axes::Both
            || out.width != step.width
            || out.height != step.height
            || o < 3
            || o * 2 >= w
            || w - o < 8
            || f > 8
            || f * 2 >= o
            || step.path.len() != h
            || step
                .path
                .iter()
                .any(|p| *p < 1.max(f) || *p > (o - 2).min(o - 1 - f))
        {
            return Err("Invalid cut recipe or mismatched source footprint".into());
        }
        let (width, height) = if step.axis == Axes::Y {
            (h, w - o)
        } else {
            (w - o, h)
        };
        let mut data = vec![0.; width * height * out.channels];
        for y in 0..h {
            for x in 0..w - o {
                let p = if x < o {
                    let cut = step.path[y] as f32;
                    let t = if f == 0 {
                        f32::from(x >= step.path[y])
                    } else {
                        ((x as f32 - cut + f as f32) / (2 * f) as f32).clamp(0., 1.)
                    };
                    let t = t * t * (3. - 2. * t);
                    let a = crate::pixels::encode_work(pixel(&out, w - o + x, y, step.axis), kind);
                    let b = crate::pixels::encode_work(pixel(&out, x, y, step.axis), kind);
                    crate::pixels::decode_work(
                        &a.iter()
                            .zip(b)
                            .map(|(a, b)| a * (1. - t) + b * t)
                            .collect::<Vec<_>>(),
                        kind,
                    )
                } else {
                    pixel(&out, x, y, step.axis).to_vec()
                };
                let index = if step.axis == Axes::Y {
                    (x * width + y) * out.channels
                } else {
                    (y * width + x) * out.channels
                };
                data[index..index + out.channels].copy_from_slice(&p);
            }
        }
        let mut next = Pixels::new(width, height, out.channels, data)?;
        next.bits = out.bits;
        out = next;
    }
    if kind == MapKind::Normal {
        for p in out.data.as_chunks_mut::<3>().0 {
            let v = crate::pixels::encode_work(p, kind);
            p.copy_from_slice(&crate::pixels::decode_work(&v, kind));
        }
    }
    Ok(out)
}
