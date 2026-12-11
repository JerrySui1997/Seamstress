//! Bounded monotone Hermite segments. Interior harmonic slopes follow PCHIP:
//! https://docs.scipy.org/doc/scipy/reference/generated/scipy.interpolate.PchipInterpolator.html
use super::{CurveInterpolation, CurveSegment, MAX_CURVE_POINTS};

pub(super) fn validate(points: &[[f32; 2]]) -> Result<(), String> {
    if !(2..=MAX_CURVE_POINTS).contains(&points.len())
        || points
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
        || points.windows(2).any(|pair| pair[1][0] - pair[0][0] < 1e-9)
    {
        return Err("Curves need 2–16 finite points with strictly increasing inputs".into());
    }
    Ok(())
}
fn endpoint(h0: f64, h1: f64, d0: f64, d1: f64) -> f64 {
    let slope = ((2. * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
    if slope.signum() != d0.signum() {
        0.
    } else if d0.signum() != d1.signum() && slope.abs() > 3. * d0.abs() {
        3. * d0
    } else {
        slope
    }
}
pub(super) fn compile(
    points: &[[f32; 2]],
    mode: CurveInterpolation,
) -> Result<Vec<CurveSegment>, String> {
    validate(points)?;
    let h: Vec<f64> = points
        .windows(2)
        .map(|p| f64::from(p[1][0]) - f64::from(p[0][0]))
        .collect();
    let d: Vec<f64> = points
        .windows(2)
        .zip(&h)
        .map(|(p, h)| (f64::from(p[1][1]) - f64::from(p[0][1])) / h)
        .collect();
    let mut slopes = vec![0.; points.len()];
    if points.len() == 2 {
        slopes.fill(d[0]);
    } else {
        slopes[0] = endpoint(h[0], h[1], d[0], d[1]);
        let last = d.len() - 1;
        slopes[last + 1] = endpoint(h[last], h[last - 1], d[last], d[last - 1]);
        for index in 1..points.len() - 1 {
            let (a, b) = (d[index - 1], d[index]);
            if a == 0. || b == 0. || a.signum() != b.signum() {
                continue;
            }
            let w1 = 2. * h[index] + h[index - 1];
            let w2 = h[index] + 2. * h[index - 1];
            slopes[index] = (w1 + w2) / (w1 / a + w2 / b);
        }
    }
    let mut result = Vec::with_capacity(points.len() - 1);
    for (index, pair) in points.windows(2).enumerate() {
        let delta = f64::from(pair[1][1]) - f64::from(pair[0][1]);
        let (a, b, c) = if mode == CurveInterpolation::Linear {
            (0., 0., delta)
        } else {
            let c = slopes[index] * h[index];
            let right = slopes[index + 1] * h[index];
            (-2. * delta + c + right, 3. * delta - 2. * c - right, c)
        };
        let coefficients = [a as f32, b as f32, c as f32, pair[0][1]];
        if coefficients.iter().any(|v| !v.is_finite()) {
            return Err("Curve coefficients exceed finite capacity".into());
        }
        result.push(CurveSegment {
            range: [pair[0][0], pair[1][0]],
            coefficients,
            end: pair[1][1],
        });
    }
    Ok(result)
}
pub(super) fn sample(segments: &[CurveSegment], value: f32) -> f32 {
    let first = &segments[0];
    let last = segments.last().unwrap();
    if value <= first.range[0] {
        return first.coefficients[3];
    }
    if value >= last.range[1] {
        return last.end;
    }
    let segment = segments
        .iter()
        .find(|segment| value <= segment.range[1])
        .unwrap();
    if value == segment.range[1] {
        return segment.end;
    }
    let t = (value - segment.range[0]) / (segment.range[1] - segment.range[0]);
    let [a, b, c, d] = segment.coefficients;
    ((a * t + b) * t + c) * t + d
}
