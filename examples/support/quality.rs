//! Validation-only measurements. No universal artistic acceptance score.
use serde::Serialize;
use texture_workshop::pixels::Pixels;

#[derive(Clone, Debug, Serialize)]
pub struct AxisQuality {
    pub wrap_rms: f64,
    pub interior_rms: f64,
    pub wrap_ratio: f64,
    pub wrap_p95: f64,
    pub strongest_line_ratio: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Quality {
    pub x: AxisQuality,
    pub y: AxisQuality,
    pub luma_std: f64,
    pub gradient_rms: f64,
}
fn visible(p: &[f32]) -> Vec<f64> {
    let alpha = matches!(p.len(), 2 | 4);
    let a = if alpha { p[p.len() - 1] as f64 } else { 1. };
    p.iter()
        .enumerate()
        .map(|(i, v)| {
            if alpha && i == p.len() - 1 {
                *v as f64
            } else {
                *v as f64 * a
            }
        })
        .collect()
}
fn delta(a: &[f32], b: &[f32]) -> f64 {
    let a = visible(a);
    let b = visible(b);
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>() / a.len() as f64
}
fn axis(image: &Pixels, y_axis: bool) -> AxisQuality {
    let (w, h) = if y_axis {
        (image.height, image.width)
    } else {
        (image.width, image.height)
    };
    let p = |x, y| {
        if y_axis {
            image.pixel(y, x)
        } else {
            image.pixel(x, y)
        }
    };
    let mut lines = vec![0.; w - 1];
    let mut wrap = Vec::with_capacity(h);
    for y in 0..h {
        wrap.push(delta(p(w - 1, y), p(0, y)));
        for (x, line) in lines.iter_mut().enumerate() {
            *line += delta(p(x, y), p(x + 1, y)) / h as f64;
        }
    }
    let interior = (lines.iter().sum::<f64>() / lines.len() as f64).sqrt();
    let rms = (wrap.iter().sum::<f64>() / h as f64).sqrt();
    wrap.sort_by(f64::total_cmp);
    AxisQuality {
        wrap_rms: rms,
        interior_rms: interior,
        wrap_ratio: rms / interior.max(1e-9),
        wrap_p95: wrap[((h - 1) as f64 * 0.95).round() as usize].sqrt(),
        strongest_line_ratio: lines.iter().copied().fold(0., f64::max).sqrt() / interior.max(1e-9),
    }
}
pub fn measure(image: &Pixels) -> Quality {
    let x = axis(image, false);
    let y = axis(image, true);
    let mut sum = 0.;
    let mut sq = 0.;
    for p in image.data.chunks_exact(image.channels) {
        let p = visible(p);
        let l = if image.channels >= 3 {
            p[0] * 0.2126 + p[1] * 0.7152 + p[2] * 0.0722
        } else {
            p[0]
        };
        sum += l;
        sq += l * l;
    }
    let n = (image.width * image.height) as f64;
    Quality {
        gradient_rms: ((x.interior_rms.powi(2) + y.interior_rms.powi(2)) / 2.).sqrt(),
        x,
        y,
        luma_std: (sq / n - (sum / n).powi(2)).max(0.).sqrt(),
    }
}
