use crate::pixels::{MapKind, Pixels};
fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn validate(image: &Pixels, points: &[Vec<[f32; 2]>]) -> Result<(), String> {
    if !(2..=65).contains(&points.len())
        || !(2..=65).contains(&points[0].len())
        || points.iter().any(|row| row.len() != points[0].len())
    {
        return Err("Guides require a rectangular 2–65 by 2–65 grid".into());
    }
    for p in points.iter().flatten() {
        if !p[0].is_finite()
            || !p[1].is_finite()
            || p[0] < 0.
            || p[1] < 0.
            || p[0] > (image.width - 1) as f32
            || p[1] > (image.height - 1) as f32
        {
            return Err("Guide is outside the layer input".into());
        }
    }
    for y in 0..points.len() - 1 {
        for x in 0..points[0].len() - 1 {
            let q = [
                points[y][x],
                points[y][x + 1],
                points[y + 1][x + 1],
                points[y + 1][x],
            ];
            for k in 0..4 {
                if cross(q[k], q[(k + 1) % 4], q[(k + 2) % 4]) <= 1e-4 {
                    return Err("A guide cell folds or collapses".into());
                }
            }
        }
    }
    Ok(())
}

fn render(
    image: &Pixels,
    width: usize,
    height: usize,
    kind: MapKind,
    map: impl Fn(f32, f32) -> [f32; 2],
) -> Result<Pixels, String> {
    if width < 8 || height < 8 || width.checked_mul(height).is_none_or(|n| n > 40_000_000) {
        return Err("Invalid warp footprint".into());
    }
    if kind == MapKind::Normal && image.channels != 3 {
        return Err("Tangent normals need three channels".into());
    }
    let mut data = Vec::with_capacity(width * height * image.channels);
    for y in 0..height {
        for x in 0..width {
            let [u, v] = map(x as f32, y as f32);
            if !u.is_finite() || !v.is_finite() {
                return Err("Non-finite warp coordinates".into());
            }
            let mut pixel = image.sample(u, v, kind);
            if kind == MapKind::Normal {
                let left = map(x.saturating_sub(1) as f32, y as f32);
                let right = map((x + 1).min(width - 1) as f32, y as f32);
                let top = map(x as f32, y.saturating_sub(1) as f32);
                let bottom = map(x as f32, (y + 1).min(height - 1) as f32);
                let dx = ((x + 1).min(width - 1) - x.saturating_sub(1)) as f32;
                let dy = ((y + 1).min(height - 1) - y.saturating_sub(1)) as f32;
                let n = pixel.iter().map(|v| v * 2. - 1.).collect::<Vec<_>>();
                let rotated = [
                    (right[0] - left[0]) / dx * n[0] - (right[1] - left[1]) / dx * n[1],
                    -(bottom[0] - top[0]) / dy * n[0] + (bottom[1] - top[1]) / dy * n[1],
                    n[2],
                ];
                pixel = crate::pixels::decode_work(&rotated, MapKind::Normal);
            }
            data.extend(pixel);
        }
    }
    let mut result = Pixels::new(width, height, image.channels, data)?;
    result.bits = image.bits;
    Ok(result)
}

pub fn perspective(image: &Pixels, q: [[f32; 2]; 4], kind: MapKind) -> Result<Pixels, String> {
    perspective_transform(image, q, |w, h, map| render(image, w, h, kind, map))
}
fn perspective_transform<T>(
    image: &Pixels,
    q: [[f32; 2]; 4],
    finish: impl FnOnce(usize, usize, &dyn Fn(f32, f32) -> [f32; 2]) -> Result<T, String>,
) -> Result<T, String> {
    validate(image, &[vec![q[0], q[1]], vec![q[3], q[2]]])?;
    let distance = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let width = ((distance(q[0], q[1]) + distance(q[3], q[2])) * 0.5).round() as usize + 1;
    let height = ((distance(q[0], q[3]) + distance(q[1], q[2])) * 0.5).round() as usize + 1;
    if width < 8 || height < 8 {
        return Err("Select an area at least 8 pixels across".into());
    }
    let destination = [
        [0., 0.],
        [(width - 1) as f32, 0.],
        [(width - 1) as f32, (height - 1) as f32],
        [0., (height - 1) as f32],
    ];
    let mut system = [[0f64; 9]; 8];
    for i in 0..4 {
        let [x, y] = destination[i].map(|v| v as f64);
        let [u, v] = q[i].map(|v| v as f64);
        system[i * 2] = [x, y, 1., 0., 0., 0., -u * x, -u * y, u];
        system[i * 2 + 1] = [0., 0., 0., x, y, 1., -v * x, -v * y, v];
    }
    for col in 0..8 {
        let pivot = (col..8)
            .max_by(|&a, &b| system[a][col].abs().total_cmp(&system[b][col].abs()))
            .unwrap();
        system.swap(col, pivot);
        let d = system[col][col];
        if d.abs() < 1e-10 {
            return Err("Perspective corners do not define a stable transform".into());
        }
        for value in &mut system[col][col..] {
            *value /= d;
        }
        let pivot_row = system[col];
        for (index, row) in system.iter_mut().enumerate() {
            if index != col {
                let f = row[col];
                for (value, pivot) in row.iter_mut().zip(pivot_row).skip(col) {
                    *value -= f * pivot;
                }
            }
        }
    }
    let m: Vec<f64> = (0..8).map(|i| system[i][8]).collect();
    finish(width, height, &|x, y| {
        let x = x as f64;
        let y = y as f64;
        let d = m[6] * x + m[7] * y + 1.;
        [
            ((m[0] * x + m[1] * y + m[2]) / d) as f32,
            ((m[3] * x + m[4] * y + m[5]) / d) as f32,
        ]
    })
}

pub fn grid(image: &Pixels, points: &[Vec<[f32; 2]>], kind: MapKind) -> Result<Pixels, String> {
    grid_transform(image, points, |w, h, map| render(image, w, h, kind, map))
}
fn grid_transform<T>(
    image: &Pixels,
    points: &[Vec<[f32; 2]>],
    finish: impl FnOnce(usize, usize, &dyn Fn(f32, f32) -> [f32; 2]) -> Result<T, String>,
) -> Result<T, String> {
    validate(image, points)?;
    let (rows, cols) = (points.len(), points[0].len());
    let map = |x: f32, y: f32| {
        let gx = x * (cols - 1) as f32 / (image.width - 1) as f32;
        let gy = y * (rows - 1) as f32 / (image.height - 1) as f32;
        let ix = (gx.floor() as usize).min(cols - 2);
        let iy = (gy.floor() as usize).min(rows - 2);
        let fx = gx - ix as f32;
        let fy = gy - iy as f32;
        std::array::from_fn(|c| {
            (points[iy][ix][c] * (1. - fx) + points[iy][ix + 1][c] * fx) * (1. - fy)
                + (points[iy + 1][ix][c] * (1. - fx) + points[iy + 1][ix + 1][c] * fx) * fy
        })
    };
    // Inspect corners and interior of each cell analytically. Avoid a dense SVD image.
    for y in 0..rows - 1 {
        for x in 0..cols - 1 {
            for fy in [0., 0.5, 1.] {
                for fx in [0., 0.5, 1.] {
                    let q00 = points[y][x];
                    let q10 = points[y][x + 1];
                    let q01 = points[y + 1][x];
                    let q11 = points[y + 1][x + 1];
                    let sx = (cols - 1) as f32 / (image.width - 1) as f32;
                    let sy = (rows - 1) as f32 / (image.height - 1) as f32;
                    let a = ((q10[0] - q00[0]) * (1. - fy) + (q11[0] - q01[0]) * fy) * sx;
                    let c = ((q10[1] - q00[1]) * (1. - fy) + (q11[1] - q01[1]) * fy) * sx;
                    let b = ((q01[0] - q00[0]) * (1. - fx) + (q11[0] - q10[0]) * fx) * sy;
                    let d = ((q01[1] - q00[1]) * (1. - fx) + (q11[1] - q10[1]) * fx) * sy;
                    let det = a * d - b * c;
                    let trace = a * a + b * b + c * c + d * d;
                    let disc = (trace * trace - 4. * det * det).max(0.).sqrt();
                    let ratio = ((trace + disc) / (trace - disc).max(1e-10)).sqrt();
                    if !(0.65..=1.5).contains(&det) || ratio > 1.6 {
                        return Err("Grid causes excessive local stretch/compression. Verify correspondences or use perspective correction first.".into());
                    }
                }
            }
        }
    }
    finish(image.width, image.height, &map)
}

fn nearest_labels(
    image: &Pixels,
    labels: &[u32],
    w: usize,
    h: usize,
    map: &dyn Fn(f32, f32) -> [f32; 2],
) -> Result<Vec<u32>, String> {
    if labels.len() != image.width * image.height {
        return Err("Categorical plane dimensions differ from warp input".into());
    }
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let [u, v] = map(x as f32, y as f32);
            if !u.is_finite() || !v.is_finite() {
                return Err("Non-finite warp coordinates".into());
            }
            let sx = u.round().clamp(0., (image.width - 1) as f32) as usize;
            let sy = v.round().clamp(0., (image.height - 1) as f32) as usize;
            out.push(labels[sy * image.width + sx]);
        }
    }
    Ok(out)
}
pub(crate) fn perspective_labels(
    image: &Pixels,
    labels: &[u32],
    q: [[f32; 2]; 4],
) -> Result<Vec<u32>, String> {
    perspective_transform(image, q, |w, h, map| {
        nearest_labels(image, labels, w, h, map)
    })
}
pub(crate) fn grid_labels(
    image: &Pixels,
    labels: &[u32],
    points: &[Vec<[f32; 2]>],
) -> Result<Vec<u32>, String> {
    grid_transform(image, points, |w, h, map| {
        nearest_labels(image, labels, w, h, map)
    })
}
