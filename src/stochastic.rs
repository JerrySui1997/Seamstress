use crate::pixels::{MapKind, Pixels, decode_work, encode_work};
fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
fn curve(v: f32, sharpness: f32) -> f32 {
    let f = v * v * (3. - 2. * v);
    let a = f.powf(sharpness);
    a / (a + (1. - f).powf(sharpness))
}
fn offsets(seed: u64, w: usize, h: usize) -> Vec<(usize, usize)> {
    let mut state = seed;
    (0..9)
        .map(|_| {
            (
                (random(&mut state) % w as u64) as usize,
                (random(&mut state) % h as u64) as usize,
            )
        })
        .collect()
}
/// Categorical companions choose the same synthesis sample with maximum blend
/// weight. IDs are never encoded as floats or interpolated into new identities.
pub(crate) fn synthesize_labels(
    labels: &[u32],
    w: usize,
    h: usize,
    seed: u64,
    scale: u32,
    sharpness: f32,
) -> Result<Vec<u32>, String> {
    if !(1..=4).contains(&scale)
        || !sharpness.is_finite()
        || !(1. ..=16.).contains(&sharpness)
        || labels.len() != w * h
        || w == 0
        || h == 0
    {
        return Err("Invalid categorical synthesis input".into());
    }
    let (width, height) = (w * scale as usize, h * scale as usize);
    if width * height > 40_000_000 {
        return Err("Stochastic result exceeds 40 million pixels".into());
    }
    let offsets = offsets(seed, w, h);
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        let gy = y as f32 * 3. / height as f32;
        let iy = gy.floor() as usize;
        let fy = curve(gy - iy as f32, sharpness);
        for x in 0..width {
            let gx = x as f32 * 3. / width as f32;
            let ix = gx.floor() as usize;
            let fx = curve(gx - ix as f32, sharpness);
            let mut best = -1.;
            let mut id = 0;
            for (dy, wy) in [(0, 1. - fy), (1, fy)] {
                for (dx, wx) in [(0, 1. - fx), (1, fx)] {
                    let weight = wx * wy;
                    if weight > best {
                        let (ox, oy) = offsets[((iy + dy) % 3) * 3 + (ix + dx) % 3];
                        id = labels[((y + oy) % h) * w + (x + ox) % w];
                        best = weight;
                    }
                }
            }
            out.push(id);
        }
    }
    Ok(out)
}
fn luma(p: &[f32], colours: usize) -> f32 {
    if colours == 3 {
        p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722
    } else {
        p[0]
    }
}
fn quantiles(image: &Pixels) -> Vec<f32> {
    let alpha = matches!(image.channels, 2 | 4);
    let colours = image.channels - usize::from(alpha);
    let mut values: Vec<(f32, f32)> = image
        .data
        .chunks_exact(image.channels)
        .filter_map(|p| {
            let w = if alpha {
                p[image.channels - 1].max(0.)
            } else {
                1.
            };
            (w > 1e-6).then(|| (luma(p, colours), w))
        })
        .collect();
    if values.is_empty() {
        return vec![];
    }
    values.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let sum = values.iter().map(|p| p.1).sum::<f32>();
    let mut out = vec![];
    let mut index = 0;
    let mut cumulative = values[0].1;
    for i in 0..1025 {
        let target = i as f32 / 1024. * sum;
        while cumulative < target && index + 1 < values.len() {
            index += 1;
            cumulative += values[index].1;
        }
        out.push(values[index].0);
    }
    out
}
pub fn synthesize(
    image: &Pixels,
    seed: u64,
    scale: u32,
    sharpness: f32,
    restore: bool,
    kind: MapKind,
) -> Result<Pixels, String> {
    if !(1..=4).contains(&scale) || !sharpness.is_finite() || !(1.0..=16.0).contains(&sharpness) {
        return Err("Stochastic scale must be 1–4 and blend sharpness 1–16".into());
    }
    if kind == MapKind::Normal && image.channels != 3 {
        return Err("Tangent normals require three channels".into());
    }
    let (w, h) = (image.width, image.height);
    let (width, height) = (w * scale as usize, h * scale as usize);
    if width * height > 40_000_000 {
        return Err("Stochastic result exceeds 40 million pixels".into());
    }
    let offsets = offsets(seed, w, h);
    let work: Vec<f32> = image
        .data
        .chunks_exact(image.channels)
        .flat_map(|p| encode_work(p, kind))
        .collect();
    let mut data = Vec::with_capacity(width * height * image.channels);
    for y in 0..height {
        let gy = y as f32 * 3. / height as f32;
        let iy = gy.floor() as usize;
        let fy = curve(gy - iy as f32, sharpness);
        for x in 0..width {
            let gx = x as f32 * 3. / width as f32;
            let ix = gx.floor() as usize;
            let fx = curve(gx - ix as f32, sharpness);
            let mut sample = vec![0.; image.channels];
            for (dy, wy) in [(0, 1. - fy), (1, fy)] {
                for (dx, wx) in [(0, 1. - fx), (1, fx)] {
                    let (ox, oy) = offsets[((iy + dy) % 3) * 3 + (ix + dx) % 3];
                    let p = (((y + oy) % h) * w + (x + ox) % w) * image.channels;
                    for c in 0..image.channels {
                        sample[c] += work[p + c] * wx * wy;
                    }
                }
            }
            data.extend(decode_work(&sample, kind));
        }
    }
    let mut out = Pixels::new(width, height, image.channels, data)?;
    out.bits = image.bits;
    if kind == MapKind::Colour && restore {
        let src = quantiles(image);
        let dst = quantiles(&out);
        if !src.is_empty() && !dst.is_empty() {
            let alpha = matches!(image.channels, 2 | 4);
            let colours = image.channels - usize::from(alpha);
            for p in out.data.chunks_exact_mut(image.channels) {
                let l = luma(p, colours);
                let hi = dst.partition_point(|v| *v < l).min(1024);
                let lo = hi.saturating_sub(1);
                let fraction = if dst[hi] - dst[lo] > 1e-8 {
                    (l - dst[lo]) / (dst[hi] - dst[lo])
                } else {
                    0.
                };
                let target = src[lo] * (1. - fraction) + src[hi] * fraction;
                let multiplier = target / l.max(1e-6);
                for value in &mut p[..colours] {
                    *value *= multiplier;
                }
            }
        }
    }
    Ok(out)
}
