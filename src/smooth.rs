use crate::pixels::Pixels;
use rustfft::{FftPlanner, num_complex::Complex32};
pub fn periodic(image: &Pixels) -> Result<Pixels, String> {
    let (w, h, c) = (image.width, image.height, image.channels);
    let mut planner = FftPlanner::<f32>::new();
    let row_forward = planner.plan_fft_forward(w);
    let col_forward = planner.plan_fft_forward(h);
    let row_inverse = planner.plan_fft_inverse(w);
    let col_inverse = planner.plan_fft_inverse(h);
    let mut out = image.clone();
    let mut column = vec![Complex32::default(); h];
    for channel in 0..c {
        let mut values = vec![Complex32::default(); w * h];
        for x in 0..w {
            let v = image.pixel(x, h - 1)[channel] - image.pixel(x, 0)[channel];
            values[x].re += v;
            values[(h - 1) * w + x].re -= v;
        }
        for y in 0..h {
            let v = image.pixel(w - 1, y)[channel] - image.pixel(0, y)[channel];
            values[y * w].re += v;
            values[y * w + w - 1].re -= v;
        }
        for row in values.chunks_exact_mut(w) {
            row_forward.process(row);
        }
        for x in 0..w {
            for y in 0..h {
                column[y] = values[y * w + x];
            }
            col_forward.process(&mut column);
            for y in 0..h {
                let divisor = 2. * (std::f32::consts::TAU * x as f32 / w as f32).cos()
                    + 2. * (std::f32::consts::TAU * y as f32 / h as f32).cos()
                    - 4.;
                values[y * w + x] = if x == 0 && y == 0 {
                    Complex32::default()
                } else {
                    column[y] / divisor
                };
            }
        }
        for x in 0..w {
            for y in 0..h {
                column[y] = values[y * w + x];
            }
            col_inverse.process(&mut column);
            for y in 0..h {
                values[y * w + x] = column[y];
            }
        }
        for row in values.chunks_exact_mut(w) {
            row_inverse.process(row);
        }
        for (i, value) in values.iter().enumerate() {
            out.data[i * c + channel] -= value.re / (w * h) as f32;
        }
    }
    Ok(out)
}
