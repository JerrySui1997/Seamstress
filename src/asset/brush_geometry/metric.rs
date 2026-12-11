//! Local sizing metrics for the two explicit pixel/texel units.
use super::*;
use glam::{DMat2, DQuat, DVec2, DVec3};

#[derive(Clone, Copy)]
pub(super) struct MetricAnchor {
    pub anchor: Anchor,
    basis: ObjectPlaneFrame,
    covariance: DMat2,
    pub minimum: f64,
    pub maximum: f64,
}

#[derive(Clone, Copy)]
pub(super) struct MetricSample {
    pub a: MetricAnchor,
    pub b: MetricAnchor,
    pub fraction: f64,
}

pub(super) struct StampDynamics {
    pub size: f32,
    pub angle: f32,
    pub size_pressure: f32,
    pub flow: f32,
    pub scatter_angle: f32,
    pub scatter_radius: f32,
}

fn axes(frame: ObjectPlaneFrame) -> (DVec3, DVec3, DVec3) {
    (
        Vec3::from(frame.tangent).as_dvec3(),
        Vec3::from(frame.bitangent).as_dvec3(),
        Vec3::from(frame.normal).as_dvec3(),
    )
}

fn spectrum(c: DMat2) -> Result<(f64, f64), String> {
    let a = c.x_axis.x;
    let b = (c.x_axis.y + c.y_axis.x) * 0.5;
    let d = c.y_axis.y;
    let largest = (a + d + (a - d).hypot(2. * b)) * 0.5;
    let diagonal_product = a * d;
    let cross_product = b * b;
    let determinant = (diagonal_product - cross_product)
        + (a.mul_add(d, -diagonal_product) - b.mul_add(b, -cross_product));
    let smallest = determinant / largest;
    if !c.is_finite()
        || !largest.is_finite()
        || smallest <= 0.
        || !smallest.is_finite()
        || largest / smallest > 1e12
    {
        return Err("Texture footprint is singular or too anisotropic; choose Object units or another plane".into());
    }
    Ok((smallest.sqrt(), largest.sqrt()))
}

fn root(c: DMat2) -> Result<(DMat2, f64), String> {
    let (minimum, maximum) = spectrum(c)?;
    let determinant_root = minimum * maximum;
    let e = (c + DMat2::IDENTITY * determinant_root) / (minimum + maximum);
    if !e.is_finite() || !e.inverse().is_finite() {
        return Err("Brush metric cannot be represented; choose Object units".into());
    }
    Ok((e, maximum))
}

fn viewport_scale(path: &SurfaceBrushFramePath, position: Vec3) -> Result<f64, String> {
    let view = path
        .view
        .as_ref()
        .ok_or("Viewport sizing requires captured view")?;
    let eye = Vec3::from(view.camera.eye).as_dvec3();
    let forward = (Vec3::from(view.camera.target).as_dvec3() - eye).normalize();
    let depth = (position.as_dvec3() - eye).dot(forward);
    let scale = 2. * depth * ((view.camera.vertical_fov_degrees as f64).to_radians() * 0.5).tan()
        / view.viewport[1] as f64;
    if !scale.is_finite() || scale <= 0. {
        return Err("Viewport scale must be finite and positive".into());
    }
    Ok(scale)
}

pub(super) fn source(
    project: &AssetProject,
    stroke: &Stroke,
    anchor: Anchor,
) -> Result<MetricAnchor, String> {
    let path = path(stroke)?;
    let basis = match path.alignment {
        BrushAlignment::FixedPlane { frame: f } => {
            frame(Vec3::from(f.tangent), Vec3::from(f.normal).normalize())
        }
        BrushAlignment::CameraPlane => {
            let camera = &path.view.as_ref().ok_or("Captured view missing")?.camera;
            let n = (Vec3::from(camera.eye) - Vec3::from(camera.target)).normalize();
            frame(Vec3::from(camera.up).cross(n).normalize(), n)
        }
        BrushAlignment::TangentPlane => tangent_frame(anchor.normal.to_array())?,
    };
    let covariance = match path.sizing {
        super::super::BrushSizing::Viewport => {
            let scale = viewport_scale(path, anchor.position)?;
            DMat2::IDENTITY * (scale * scale)
        }
        super::super::BrushSizing::Texture => {
            let triangle = &project.mesh.triangles[anchor.triangle as usize];
            let vertices = triangle
                .vertices
                .map(|i| &project.mesh.vertices[i as usize]);
            let p = vertices.map(|v| Vec3::from(v.position).as_dvec3());
            let uv = vertices.map(|v| glam::Vec2::from(v.uv).as_dvec2());
            let edge_uv = DMat2::from_cols(uv[1] - uv[0], uv[2] - uv[0]);
            if !edge_uv.is_finite()
                || edge_uv.determinant() == 0.
                || stroke.reference_resolution.contains(&0)
            {
                return Err("Texture sizing needs nondegenerate UVs and reference resolution; choose Object units".into());
            }
            let inverse = edge_uv.inverse();
            let du = ((p[1] - p[0]) * inverse.x_axis.x + (p[2] - p[0]) * inverse.x_axis.y)
                / stroke.reference_resolution[0] as f64;
            let dv = ((p[1] - p[0]) * inverse.y_axis.x + (p[2] - p[0]) * inverse.y_axis.y)
                / stroke.reference_resolution[1] as f64;
            let (t, b, _) = axes(basis);
            let projected = DMat2::from_cols(
                DVec2::new(t.dot(du), b.dot(du)),
                DVec2::new(t.dot(dv), b.dot(dv)),
            );
            projected * projected.transpose()
        }
        super::super::BrushSizing::Object => DMat2::IDENTITY,
    };
    let (minimum, maximum) = spectrum(covariance)?;
    Ok(MetricAnchor {
        anchor,
        basis,
        covariance,
        minimum,
        maximum,
    })
}

impl MetricAnchor {
    pub fn validate_compiled(self, stroke: &Stroke, minimum_size: f32) -> Result<(), String> {
        let pressure = stroke
            .brush
            .dynamics
            .size_pressure
            .response(self.anchor.pressure);
        MetricSample {
            a: self,
            b: self,
            fraction: 0.,
        }
        .compile(
            stroke,
            self.anchor,
            self.basis,
            Vec3::ZERO,
            0,
            StampDynamics {
                size: minimum_size,
                angle: stroke.brush.angle,
                size_pressure: pressure,
                flow: 1.,
                scatter_angle: 0.,
                scatter_radius: 0.,
            },
        )
        .map(|_| ())
    }
    fn in_frame(self, basis: ObjectPlaneFrame, tangent: bool) -> DMat2 {
        if !tangent {
            return self.covariance;
        }
        let (t, b, n) = axes(self.basis);
        let (s, u, normal) = axes(basis);
        let rotation = DQuat::from_rotation_arc(n.normalize(), normal.normalize());
        let t = rotation * t;
        let b = rotation * b;
        let r = DMat2::from_cols(
            DVec2::new(s.dot(t), u.dot(t)),
            DVec2::new(s.dot(b), u.dot(b)),
        );
        r * self.covariance * r.transpose()
    }
}

impl MetricSample {
    pub fn compile(
        self,
        stroke: &Stroke,
        anchor: Anchor,
        basis: ObjectPlaneFrame,
        direction: Vec3,
        component: u32,
        dynamics: StampDynamics,
    ) -> Result<FrameStamp, String> {
        let StampDynamics {
            size,
            mut angle,
            size_pressure,
            flow,
            scatter_angle,
            scatter_radius,
        } = dynamics;
        let path = path(stroke)?;
        let tangent = matches!(path.alignment, BrushAlignment::TangentPlane);
        let (e, maximum) = if path.sizing == super::super::BrushSizing::Viewport {
            // Scatter moves the footprint after its unscattered depth has set scale.
            let scale = viewport_scale(path, anchor.position)?;
            (DMat2::IDENTITY * scale, scale)
        } else {
            root(
                self.a.in_frame(basis, tangent) * (1. - self.fraction)
                    + self.b.in_frame(basis, tangent) * self.fraction,
            )?
        };
        let inverse = e.inverse();
        let (t, b, n) = axes(basis);
        let projected =
            inverse * DVec2::new(direction.as_dvec3().dot(t), direction.as_dvec3().dot(b));
        if stroke.brush.dynamics.follow_direction && projected.length_squared() > 1e-12 {
            angle += projected.y.atan2(projected.x) as f32;
        }
        let scatter = e
            * DVec2::new(scatter_angle.cos() as f64, scatter_angle.sin() as f64)
            * (scatter_radius as f64 * stroke.brush.radius as f64);
        let centre = anchor.position.as_dvec3() + t * scatter.x + b * scatter.y;
        let radius = stroke.brush.radius as f64 * size as f64 * size_pressure as f64;
        let reciprocal = if radius == 0. { 0. } else { radius.recip() };
        let row_u = (t * inverse.x_axis.x + b * inverse.y_axis.x) * reciprocal;
        let row_v = (t * inverse.x_axis.y + b * inverse.y_axis.y) * reciprocal;
        let a = t * e.x_axis.x + b * e.x_axis.y;
        let b = t * e.y_axis.x + b * e.y_axis.y;
        let depth = path.reach.depth_radius as f64 * radius * maximum;
        let extent =
            DVec3::new(a.x.hypot(b.x), a.y.hypot(b.y), a.z.hypot(b.z)) * radius + n.abs() * depth;
        let low = (centre - extent).as_vec3();
        let high = (centre + extent).as_vec3();
        if !e.is_finite()
            || !inverse.is_finite()
            || !row_u.as_vec3().is_finite()
            || !row_v.as_vec3().is_finite()
            || !low.is_finite()
            || !high.is_finite()
            || !(depth as f32).is_finite()
            || (radius > 0.
                && (row_u.as_vec3().length_squared() == 0.
                    || row_v.as_vec3().length_squared() == 0.))
        {
            return Err("Compiled brush metric is not representable; increase radius or choose Object units".into());
        }
        Ok(FrameStamp {
            point: centre.as_vec3().extend(anchor.pressure).to_array(),
            normal: anchor.normal.extend(stroke.brush.radius * size).to_array(),
            uv: [angle, 0., component as f32, 1.],
            dynamics: [size_pressure, flow, 0., 0.],
            plane_u: row_u.as_vec3().extend(0.).to_array(),
            plane_v: row_v.as_vec3().extend(0.).to_array(),
            plane_depth: n.as_vec3().extend(depth as f32).to_array(),
            bounds: (low.to_array(), high.to_array()),
        })
    }
}

impl MetricAnchor {
    pub(super) fn world_ellipse(self) -> Result<[DVec3; 2], String> {
        let (ellipse, _) = root(self.covariance)?;
        let (t, b, _) = axes(self.basis);
        Ok([
            t * ellipse.x_axis.x + b * ellipse.x_axis.y,
            t * ellipse.y_axis.x + b * ellipse.y_axis.y,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(basis: ObjectPlaneFrame, covariance: DMat2) -> MetricAnchor {
        let (minimum, maximum) = spectrum(covariance).unwrap();
        MetricAnchor {
            anchor: Anchor {
                position: Vec3::ZERO,
                normal: Vec3::from(basis.normal),
                pressure: 1.,
                triangle: 0,
            },
            basis,
            covariance,
            minimum,
            maximum,
        }
    }

    #[test]
    fn rotated_endpoint_covariances_match_independent_halfway_values() {
        let first = endpoint(
            ObjectPlaneFrame {
                tangent: Vec3::X.to_array(),
                bitangent: Vec3::Y.to_array(),
                normal: Vec3::Z.to_array(),
            },
            DMat2::from_diagonal(DVec2::new(4., 1.)) / 10000.,
        );
        let last = endpoint(
            ObjectPlaneFrame {
                tangent: Vec3::Y.to_array(),
                bitangent: Vec3::Z.to_array(),
                normal: Vec3::X.to_array(),
            },
            DMat2::from_diagonal(DVec2::new(9., 1.)) / 10000.,
        );
        let basis = ObjectPlaneFrame {
            tangent: Vec3::Y.to_array(),
            bitangent: ((-Vec3::X + Vec3::Z) / 2f32.sqrt()).to_array(),
            normal: ((Vec3::X + Vec3::Z) / 2f32.sqrt()).to_array(),
        };
        let c = (first.in_frame(basis, true) + last.in_frame(basis, true)) * 0.5;
        assert!((c.x_axis.x - 0.0005).abs() < 1e-10);
        assert!((c.y_axis.y - 0.00025).abs() < 1e-10);
        assert!(c.x_axis.y.abs() < 1e-10);
        let gauge = DMat2::from_angle(0.7);
        let t = Vec3::X * gauge.x_axis.x as f32 + Vec3::Y * gauge.x_axis.y as f32;
        let b = Vec3::X * gauge.y_axis.x as f32 + Vec3::Y * gauge.y_axis.y as f32;
        let gauged = endpoint(
            ObjectPlaneFrame {
                tangent: t.to_array(),
                bitangent: b.to_array(),
                normal: Vec3::Z.to_array(),
            },
            gauge.transpose() * first.covariance * gauge,
        );
        let delta = gauged.in_frame(basis, true) - first.in_frame(basis, true);
        assert!(delta.to_cols_array().iter().all(|v| v.abs() < 1e-10));
    }

    #[test]
    fn squared_condition_boundary_and_singular_metrics_are_checked() {
        assert!(spectrum(DMat2::from_diagonal(DVec2::new(1e12, 1.))).is_ok());
        assert!(spectrum(DMat2::from_diagonal(DVec2::new(1e12 + 1., 1.))).is_err());
        assert!(spectrum(DMat2::from_diagonal(DVec2::new(1., 0.))).is_err());
        assert!(spectrum(DMat2::from_diagonal(DVec2::new(f64::NAN, 1.))).is_err());
    }

    #[test]
    fn independent_endpoint_gauges_cancel_along_three_normal_sequence() {
        let frames = [
            ObjectPlaneFrame {
                tangent: [1., 0., 0.],
                bitangent: [0., 1., 0.],
                normal: [0., 0., 1.],
            },
            ObjectPlaneFrame {
                tangent: [0., 1., 0.],
                bitangent: [0., 0., 1.],
                normal: [1., 0., 0.],
            },
            ObjectPlaneFrame {
                tangent: [0., 0., 1.],
                bitangent: [1., 0., 0.],
                normal: [0., 1., 0.],
            },
        ];
        let original =
            frames.map(|frame| endpoint(frame, DMat2::from_diagonal(DVec2::new(4., 1.))));
        let gauged = std::array::from_fn::<_, 3, _>(|i| {
            let rotation = DMat2::from_angle([0.37, -0.82, 1.13][i]);
            let (t, b, _) = axes(frames[i]);
            endpoint(
                ObjectPlaneFrame {
                    tangent: (t * rotation.x_axis.x + b * rotation.x_axis.y)
                        .as_vec3()
                        .to_array(),
                    bitangent: (t * rotation.y_axis.x + b * rotation.y_axis.y)
                        .as_vec3()
                        .to_array(),
                    normal: frames[i].normal,
                },
                rotation.transpose() * original[i].covariance * rotation,
            )
        });
        let diagonal = 2f32.sqrt();
        let emitted = [
            (0, 0., Vec3::Y, -Vec3::X, Vec3::Z, DVec2::new(1., 4.)),
            (
                0,
                0.5,
                Vec3::Y,
                (-Vec3::X + Vec3::Z) / diagonal,
                (Vec3::X + Vec3::Z) / diagonal,
                DVec2::splat(2.5),
            ),
            (0, 1., Vec3::Y, Vec3::Z, Vec3::X, DVec2::new(4., 1.)),
            (
                1,
                0.5,
                (-Vec3::X + Vec3::Y) / diagonal,
                Vec3::Z,
                (Vec3::X + Vec3::Y) / diagonal,
                DVec2::splat(2.5),
            ),
            (1, 1., -Vec3::X, Vec3::Z, Vec3::Y, DVec2::new(1., 4.)),
        ];
        for (segment, fraction, t, b, n, expected) in emitted {
            let frame = ObjectPlaneFrame {
                tangent: t.to_array(),
                bitangent: b.to_array(),
                normal: n.to_array(),
            };
            for endpoints in [&original, &gauged] {
                let covariance = endpoints[segment].in_frame(frame, true) * (1. - fraction)
                    + endpoints[segment + 1].in_frame(frame, true) * fraction;
                let difference = covariance - DMat2::from_diagonal(expected);
                assert!(
                    difference
                        .to_cols_array()
                        .iter()
                        .all(|value| value.abs() < 1e-6)
                );
            }
        }
    }
}
