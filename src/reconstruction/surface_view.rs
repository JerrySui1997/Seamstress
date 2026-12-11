//! Bounded, physically scaled CPU heightfield inspection (orthographic, z buffered).
use crate::pixels::Pixels;

#[derive(Clone, Debug)]
pub struct SurfaceView {
    pub yaw: f32,
    pub pitch: f32,
    pub light_angle: f32,
    pub light_elevation: f32,
}
impl Default for SurfaceView {
    fn default() -> Self {
        Self {
            yaw: -0.25,
            pitch: 0.85,
            light_angle: -0.7,
            light_elevation: 0.9,
        }
    }
}
pub fn render(
    height: &Pixels,
    normal: &Pixels,
    view: &SurfaceView,
    width: usize,
    height_px: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Pixels, String> {
    super::relief::validate_image(height, Some(1))?;
    super::relief::validate_image(normal, Some(3))?;
    if height.width != normal.width
        || height.height != normal.height
        || !(8..=1024).contains(&width)
        || !(8..=1024).contains(&height_px)
        || [view.yaw, view.pitch, view.light_angle, view.light_elevation]
            .iter()
            .any(|x| !x.is_finite())
    {
        return Err("Invalid heightfield view dimensions or camera".into());
    }
    if cancel() {
        return Err("Surface view superseded".into());
    }
    let longest = height.width.max(height.height) as f32;
    let nw =
        ((height.width as f32 / longest * 384.).round() as usize).clamp(2, height.width.min(384));
    let nh =
        ((height.height as f32 / longest * 384.).round() as usize).clamp(2, height.height.min(384));
    let (sy, cy) = view.yaw.sin_cos();
    let (sp, cp) = view.pitch.sin_cos();
    let right = [cy, sy, 0.];
    let up = [-sy * sp, cy * sp, cp];
    let camera = [sy * cp, -cy * cp, sp];
    // The same texel unit is used on x, y and z. No depth normalization occurs.
    let mut vertices = Vec::with_capacity(nw * nh);
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for y in 0..nh {
        if cancel() {
            return Err("Surface view superseded".into());
        }
        for x in 0..nw {
            let px = x as f32 * (height.width - 1) as f32 / (nw - 1) as f32;
            let py = y as f32 * (height.height - 1) as f32 / (nh - 1) as f32;
            let pos = [
                px - (height.width - 1) as f32 * 0.5,
                (height.height - 1) as f32 * 0.5 - py,
                sample(height, px, py, 0),
            ];
            let sx = dot(pos, right);
            let sy = dot(pos, up);
            bounds[0] = bounds[0].min(sx);
            bounds[1] = bounds[1].min(sy);
            bounds[2] = bounds[2].max(sx);
            bounds[3] = bounds[3].max(sy);
            vertices.push(Vertex {
                p: [sx, sy, dot(pos, camera)],
                n: [
                    sample(normal, px, py, 0) * 2. - 1.,
                    sample(normal, px, py, 1) * 2. - 1.,
                    sample(normal, px, py, 2) * 2. - 1.,
                ],
            });
        }
    }
    let scale = (width as f32 * 0.9 / (bounds[2] - bounds[0]).max(1.))
        .min(height_px as f32 * 0.9 / (bounds[3] - bounds[1]).max(1.));
    for v in &mut vertices {
        v.p[0] = (v.p[0] - (bounds[0] + bounds[2]) * 0.5) * scale + width as f32 * 0.5;
        v.p[1] = height_px as f32 * 0.5 - (v.p[1] - (bounds[1] + bounds[3]) * 0.5) * scale;
    }
    let light = [
        view.light_angle.cos() * view.light_elevation.cos(),
        view.light_angle.sin() * view.light_elevation.cos(),
        view.light_elevation.sin(),
    ];
    // Background has no fabricated normal, shadow or material contribution.
    let mut image = Pixels::new(width, height_px, 3, vec![0.105; width * height_px * 3])?;
    let mut depth = vec![f32::NEG_INFINITY; width * height_px];
    for y in 0..nh - 1 {
        if cancel() {
            return Err("Surface view superseded".into());
        }
        for x in 0..nw - 1 {
            let a = y * nw + x;
            let b = a + 1;
            let c = a + nw;
            let d = c + 1;
            triangle(
                [vertices[a], vertices[b], vertices[d]],
                light,
                &mut image,
                &mut depth,
            );
            triangle(
                [vertices[a], vertices[d], vertices[c]],
                light,
                &mut image,
                &mut depth,
            );
        }
    }
    Ok(image)
}
#[derive(Clone, Copy)]
struct Vertex {
    p: [f32; 3],
    n: [f32; 3],
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sample(p: &Pixels, x: f32, y: f32, c: usize) -> f32 {
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(p.width - 1);
    let y1 = (y0 + 1).min(p.height - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let at = |x, y| p.data[(y * p.width + x) * p.channels + c];
    (at(x0, y0) * (1. - fx) + at(x1, y0) * fx) * (1. - fy)
        + (at(x0, y1) * (1. - fx) + at(x1, y1) * fx) * fy
}
fn triangle(v: [Vertex; 3], light: [f32; 3], image: &mut Pixels, depth: &mut [f32]) {
    let edge = |a: [f32; 3], b: [f32; 3], x: f32, y: f32| {
        (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
    };
    let area = edge(v[0].p, v[1].p, v[2].p[0], v[2].p[1]);
    if area.abs() < 1e-7 {
        return;
    }
    let minx = v
        .iter()
        .map(|v| v.p[0])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.) as usize;
    let maxx = v
        .iter()
        .map(|v| v.p[0])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .min((image.width - 1) as f32) as usize;
    let miny = v
        .iter()
        .map(|v| v.p[1])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.) as usize;
    let maxy = v
        .iter()
        .map(|v| v.p[1])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .min((image.height - 1) as f32) as usize;
    for y in miny..=maxy {
        for x in minx..=maxx {
            let weights = [
                edge(v[1].p, v[2].p, x as f32 + 0.5, y as f32 + 0.5) / area,
                edge(v[2].p, v[0].p, x as f32 + 0.5, y as f32 + 0.5) / area,
                edge(v[0].p, v[1].p, x as f32 + 0.5, y as f32 + 0.5) / area,
            ];
            if weights.iter().any(|w| *w < -1e-5) {
                continue;
            }
            let z = (0..3).map(|i| v[i].p[2] * weights[i]).sum::<f32>();
            let index = y * image.width + x;
            if z <= depth[index] {
                continue;
            }
            depth[index] = z;
            let mut n = [0.; 3];
            for c in 0..3 {
                n[c] = (0..3).map(|i| v[i].n[c] * weights[i]).sum();
            }
            let length = dot(n, n).sqrt().max(1e-6);
            for c in &mut n {
                *c /= length;
            }
            let intensity = 0.23 + 0.62 * dot(n, light).max(0.);
            for c in 0..3 {
                image.data[index * 3 + c] = intensity;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reconstruction::relief::normals_from_height;
    fn field(w: usize, h: usize, gain: f32) -> (Pixels, Pixels) {
        let p = Pixels::new(
            w,
            h,
            1,
            (0..w * h)
                .map(|i| {
                    let x = (i % w) as f32 / (w - 1) as f32;
                    let y = (i / w) as f32 / (h - 1) as f32;
                    gain * (x * std::f32::consts::PI).sin() * (y * std::f32::consts::PI).sin()
                })
                .collect(),
        )
        .unwrap();
        let n = normals_from_height(&p, 1. / w as f32, false, &|| false).unwrap();
        (p, n)
    }
    #[test]
    fn displacement_and_moving_light_change_the_render() {
        let (h, n) = field(96, 48, 25.);
        let v = SurfaceView::default();
        let a = render(&h, &n, &v, 192, 128, &|| false).unwrap();
        let b = render(
            &h,
            &n,
            &SurfaceView {
                light_angle: 2.,
                ..v.clone()
            },
            192,
            128,
            &|| false,
        )
        .unwrap();
        assert!(
            a.data
                .iter()
                .zip(&b.data)
                .map(|(x, y)| (x - y).abs())
                .sum::<f32>()
                > 100.
        );
        let (flat, nf) = field(96, 48, 0.);
        let c = render(&flat, &nf, &v, 192, 128, &|| false).unwrap();
        assert_ne!(a, c);
    }
    #[test]
    fn physical_scale_and_non_square_aspect_are_preserved() {
        let (h, n) = field(96, 48, 20.);
        let (mut hh, nn) = field(192, 96, 40.);
        // Same physical shape at twice the source resolution.
        let a = render(&h, &n, &SurfaceView::default(), 192, 128, &|| false).unwrap();
        let b = render(&hh, &nn, &SurfaceView::default(), 192, 128, &|| false).unwrap();
        let error = a
            .data
            .iter()
            .zip(&b.data)
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / a.data.len() as f32;
        assert!(error < 0.015, "scale error {error}");
        hh.data.fill(0.);
        let flat = normals_from_height(&hh, 1. / 192., false, &|| false).unwrap();
        let top = render(
            &hh,
            &flat,
            &SurfaceView {
                yaw: 0.,
                pitch: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
            256,
            256,
            &|| false,
        )
        .unwrap();
        let mut bounds = [256, 256, 0, 0];
        for y in 0..256 {
            for x in 0..256 {
                if top.data[(y * 256 + x) * 3] > 0.3 {
                    bounds[0] = bounds[0].min(x);
                    bounds[1] = bounds[1].min(y);
                    bounds[2] = bounds[2].max(x);
                    bounds[3] = bounds[3].max(y);
                }
            }
        }
        let aspect = (bounds[2] - bounds[0]) as f32 / (bounds[3] - bounds[1]) as f32;
        assert!((aspect - 2.).abs() < 0.05, "aspect {aspect}");
    }
    #[test]
    fn cancellation_and_output_limit() {
        let (h, n) = field(32, 32, 5.);
        assert!(render(&h, &n, &SurfaceView::default(), 128, 128, &|| true).is_err());
        assert!(render(&h, &n, &SurfaceView::default(), 1025, 128, &|| false).is_err());
    }
    #[test]
    fn nearer_triangles_occlude_farther_ones_in_either_draw_order() {
        let near = [
            Vertex {
                p: [1., 1., 8.],
                n: [0., 0., 1.],
            },
            Vertex {
                p: [7., 1., 8.],
                n: [0., 0., 1.],
            },
            Vertex {
                p: [1., 7., 8.],
                n: [0., 0., 1.],
            },
        ];
        let mut far = near;
        for v in &mut far {
            v.p[2] = 2.;
            v.n = [1., 0., 0.];
        }
        for order in [[near, far], [far, near]] {
            let mut im = Pixels::new(8, 8, 3, vec![0.; 192]).unwrap();
            let mut z = vec![f32::NEG_INFINITY; 64];
            for t in order {
                triangle(t, [0., 0., 1.], &mut im, &mut z);
            }
            assert_eq!(z[2 * 8 + 2], 8.);
            assert!((im.data[(2 * 8 + 2) * 3] - 0.85).abs() < 1e-5);
        }
    }
}
