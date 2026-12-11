use super::*;
use crate::asset::object_projection::{Axis, HeightTransfer, Mapping, Transform};
use glam::{DQuat, DVec3, Vec3};

fn fixture(normal: Vec3, mirrored: bool) -> AssetProject {
    let n = normal.normalize();
    let u = n.any_orthonormal_vector();
    let v = n.cross(u);
    let mut obj = String::new();
    for p in [-u - v, u - v, u + v, -u + v] {
        obj.push_str(&format!("v {} {} {}\n", p.x, p.y, p.z));
    }
    if mirrored {
        obj.push_str("vt 1 0\nvt 0 0\nvt 0 1\nvt 1 1\n");
    } else {
        obj.push_str("vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n");
    }
    obj.push_str(&format!(
        "vn {} {} {}\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n",
        n.x, n.y, n.z
    ));
    AssetProject::new(
        mesh::from_obj(obj.as_bytes(), "normal orientation oracle").unwrap(),
        [16, 16],
    )
    .unwrap()
}

fn image(project: &mut AssetProject, rgba: [f32; 4], channel: Channel) -> String {
    use sha2::{Digest, Sha256};
    let bytes = sampling::encode_map(
        &Pixels::new(8, 8, 4, rgba.repeat(64)).unwrap(),
        channel,
        &|| false,
    )
    .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Exact float oracle".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    key
}

#[test]
fn compiling_image_references_keeps_texels_out_of_program_metadata() {
    let mut project = fixture(Vec3::Z, false);
    let first = image(&mut project, [0.1, 0.2, 0.3, 1.], Channel::BaseColor);
    let second = image(&mut project, [0.4, 0.5, 0.6, 1.], Channel::BaseColor);
    let mut decoded = HashMap::new();
    let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
    let start = program.data.len();

    assert_eq!(program.image(Some(&first)).unwrap() as usize, start);
    assert_eq!(program.image(Some(&second)).unwrap() as usize, start + 1);
    assert_eq!(program.image(Some(&first)).unwrap() as usize, start);
    assert_eq!(program.data.len(), start + 2);

    program.resource_limit = (start + 2 * (1 + 64)) * 16;
    assert_eq!(program.packed_data_bytes(), program.resource_limit);
    assert!(program.object_tangent_table(&|| false).is_err());
    program.assign_image_addresses();
    assert_eq!(program.data[start], [(start + 2) as f32, 8., 8., 0.]);
    assert_eq!(program.data[start + 1], [(start + 2 + 64) as f32, 8., 8., 0.]);
}

#[test]
fn object_projection_tangent_preparation_obeys_capacity_and_cancellation_without_authored_changes()
{
    let project = fixture(Vec3::new(0.2, 0.3, 0.9), true);
    let before = project.clone();
    let mut decoded = HashMap::new();
    let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
    let original = program.data.len();
    assert!(
        program
            .object_tangent_table(&|| true)
            .unwrap_err()
            .contains("cancelled")
    );
    assert_eq!(program.object_tangents, None);
    assert_eq!(program.data.len(), original);
    program.resource_limit = (original + project.mesh.triangles.len() * 3 - 1) * 16;
    assert!(
        program
            .object_tangent_table(&|| false)
            .unwrap_err()
            .contains("capacity")
    );
    assert_eq!(program.object_tangents, None);
    assert_eq!(program.data.len(), original);
    assert_eq!(project, before);
}

#[test]
fn object_projection_transparent_texels_do_not_bleed_data_height_or_normal_direction() {
    use sha2::{Digest, Sha256};
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","transparent normal/data edge").unwrap();
    let mut project = AssetProject::new(mesh, [8, 8]).unwrap();
    let mut add = |normal: bool| {
        let pixels: Vec<f32> = (0..64)
            .flat_map(|i| {
                if i % 8 < 4 {
                    if normal {
                        [0.5, 0.5, 1., 1.]
                    } else {
                        [0.25, 0.25, 0.25, 1.]
                    }
                } else if normal {
                    [1., 0., 0., 0.]
                } else {
                    [1., 1., 1., 0.]
                }
            })
            .collect();
        let bytes = sampling::encode_map(
            &Pixels::new(8, 8, 4, pixels).unwrap(),
            if normal {
                Channel::Normal
            } else {
                Channel::Roughness
            },
            &|| false,
        )
        .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: "Transparent RGB adversary".into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        key
    };
    let scalar = add(false);
    let normal = add(true);
    let mut layer = MaterialLayer::new(
        2,
        "Filtered material edge",
        MaterialOperation::Projection {
            mapping: Mapping::ObjectPlanar {
                axis: Axis::Z,
                transform: Transform {
                    origin: [0.5, 0.5, 0.],
                    rotation_degrees: [0.; 3],
                    tile_size: [1.; 3],
                },
                height: HeightTransfer {
                    scale_metres: 0.004,
                    midlevel: 0.25,
                },
            },
            images: [
                (Channel::Roughness, scalar.clone()),
                (Channel::Height, scalar),
                (Channel::Normal, normal),
            ]
            .into(),
            offset: [-0.0625, 0.],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    layer.channels = [Channel::Roughness, Channel::Height, Channel::Normal]
        .map(|c| (c, [1.; 4]))
        .into();
    project.texture_sets[0].layers = vec![layer];
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let maps = evaluator
        .evaluate_source_window(&project, 1, [8, 8], [0, 0, 8, 8], &Channel::ALL, &|| false)
        .unwrap();
    let edge = (3 * 8 + 3) * 4;
    assert!(
        (maps.maps[&Channel::Roughness].data[edge] - 0.45).abs() < 1e-6,
        "transparent data must not change its visible source value"
    );
    assert!(
        maps.maps[&Channel::Height].data[edge].abs() < 1e-8,
        "transparent red must not create physical relief"
    );
    assert!(
        maps.maps[&Channel::Normal].data[edge..edge + 3]
            .iter()
            .zip([0.5, 0.5, 1.])
            .all(|(a, b)| (*a - b).abs() < 2e-6),
        "transparent RGB must not tilt a neutral normal"
    );
}

fn projection(project: &mut AssetProject, mapping: Mapping, normal: [f32; 4]) {
    let normal = image(project, normal, Channel::Normal);
    let scalar = image(project, [0.75, 0.75, 0.75, 1.], Channel::Roughness);
    let mut layer = MaterialLayer::new(
        2,
        "Object material",
        MaterialOperation::Projection {
            images: [
                (Channel::Normal, normal),
                (Channel::Roughness, scalar.clone()),
                (Channel::Height, scalar),
            ]
            .into(),
            mapping,
            offset: [0.; 2],
            scale: [-1., 2.],
            rotation: 0.7,
            repeat: true,
        },
    );
    layer.channels = [
        (Channel::Normal, [0., 0., 1., 1.]),
        (Channel::Roughness, [0.; 4]),
        (Channel::Height, [0.; 4]),
    ]
    .into();
    project.texture_sets[0].layers = vec![layer];
}

fn mapping(triplanar: bool) -> Mapping {
    let transform = Transform {
        origin: [0.; 3],
        rotation_degrees: [15., -20., 35.],
        tile_size: [0.6, 1.1, 1.7],
    };
    let height = HeightTransfer {
        scale_metres: 0.004,
        midlevel: 0.25,
    };
    if triplanar {
        Mapping::Triplanar {
            transform,
            blend_sharpness: 4.,
            height,
        }
    } else {
        Mapping::ObjectPlanar {
            axis: Axis::Z,
            transform,
            height,
        }
    }
}

// Independent reference: rotate the authored chart detail by a quaternion that
// carries chart +Z onto the actual smooth normal, then use the mesh's renderer TBN.
fn expected_normal(project: &AssetProject, mapping: &Mapping, detail: DVec3) -> DVec3 {
    let (transform, triplanar) = match mapping {
        Mapping::ObjectPlanar { transform, .. } => (transform, false),
        Mapping::Triplanar { transform, .. } => (transform, true),
        _ => unreachable!(),
    };
    let vertex = &project.mesh.vertices[0];
    let n = DVec3::from(vertex.normal.map(f64::from));
    let r = transform.rotation();
    let local_n = r.transpose() * n;
    let weights = if triplanar {
        local_n.abs().powf(4.)
    } else {
        DVec3::Z
    };
    let mut mixed = DVec3::ZERO;
    let angle = 0.7_f64;
    for axis in 0..3 {
        if weights[axis] == 0. {
            continue;
        }
        let sign = if local_n[axis] < 0. { -1. } else { 1. };
        let u_index = (axis + 1) % 3;
        let v_index = (axis + 2) % 3;
        let u = r.col(u_index) * sign;
        let v = r.col(v_index);
        let w = r.col(axis) * sign;
        let t = -(u * (angle.cos() * f64::from(transform.tile_size[u_index]))
            + v * (angle.sin() * f64::from(transform.tile_size[v_index])))
        .normalize();
        let dv = -u * (angle.sin() * f64::from(transform.tile_size[u_index]))
            + v * (angle.cos() * f64::from(transform.tile_size[v_index]));
        let b = w.cross(t) * if w.cross(t).dot(dv) < 0. { -1. } else { 1. };
        let chart_n = DVec3::new(n.dot(t), n.dot(b), n.dot(w));
        let lifted = DQuat::from_rotation_arc(DVec3::Z, chart_n.normalize()) * detail;
        mixed += (t * lifted.x + b * lifted.y + w * lifted.z) * weights[axis];
    }
    let mixed = mixed.normalize();
    let t = DVec3::new(
        vertex.tangent[0] as f64,
        vertex.tangent[1] as f64,
        vertex.tangent[2] as f64,
    );
    let b = n.cross(t) * f64::from(vertex.tangent[3]);
    DVec3::new(mixed.dot(t), mixed.dot(b), mixed.dot(n)).normalize() * 0.5 + DVec3::splat(0.5)
}

#[test]
fn object_projection_neutral_normal_preserves_smooth_surface_and_height_is_physical() {
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for triplanar in [false, true] {
        for mirrored in [false, true] {
            for normal in [Vec3::new(0.6, 0.3, 0.74), Vec3::new(-0.4, 0.7, -0.59)] {
                let mut project = fixture(normal, mirrored);
                projection(&mut project, mapping(triplanar), [0.5, 0.5, 1., 1.]);
                // Raw material source omits height-derived normals, so the two
                // invariants cannot accidentally mask one another.
                let maps = evaluator
                    .evaluate_source_window(
                        &project,
                        1,
                        [16, 16],
                        [0, 0, 16, 16],
                        &Channel::ALL,
                        &|| false,
                    )
                    .unwrap();
                for pixel in maps.maps[&Channel::Normal].data.chunks_exact(4) {
                    assert!(
                        pixel
                            .iter()
                            .zip([0.5, 0.5, 1., 1.])
                            .all(|(a, b)| (*a - b).abs() < 3e-5),
                        "neutral mode={triplanar} mirror={mirrored}: {pixel:?}"
                    );
                }
                assert!(
                    maps.maps[&Channel::Height]
                        .data
                        .chunks_exact(4)
                        .all(|p| (p[0] - 0.002).abs() < 1e-6),
                    "height mode={triplanar}"
                );
                assert!(
                    maps.maps[&Channel::Roughness]
                        .data
                        .chunks_exact(4)
                        .all(|p| (p[0] - 0.75).abs() < 1e-6)
                );
            }
        }
    }
}

#[test]
fn object_projection_asymmetric_normal_uses_rotated_chart_and_actual_mirrored_tangent_frame() {
    let detail = DVec3::new(0.3, -0.4, 0.75_f64.sqrt());
    let encoded = (detail * 0.5 + DVec3::splat(0.5)).as_vec3().to_array();
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for triplanar in [false, true] {
        for mirrored in [false, true] {
            let mut project = fixture(Vec3::new(-0.4, 0.7, -0.59), mirrored);
            let mapping = mapping(triplanar);
            let expected = expected_normal(&project, &mapping, detail)
                .as_vec3()
                .to_array();
            projection(
                &mut project,
                mapping,
                [encoded[0], encoded[1], encoded[2], 1.],
            );
            let maps = evaluator
                .evaluate_source_window(
                    &project,
                    1,
                    [16, 16],
                    [0, 0, 16, 16],
                    &Channel::ALL,
                    &|| false,
                )
                .unwrap();
            for pixel in maps.maps[&Channel::Normal].data.chunks_exact(4) {
                assert!(
                    pixel[..3]
                        .iter()
                        .zip(expected)
                        .all(|(a, b)| (*a - b).abs() < 3e-5),
                    "mode={triplanar} mirror={mirrored}: actual{pixel:?} expected{expected:?}"
                );
            }
        }
    }
}

#[test]
fn object_projection_curved_split_atlas_keeps_material_channels_aligned_in_object_space() {
    use sha2::{Digest, Sha256};
    let mut obj = String::new();
    for segment in 0..16 {
        let mut indices = Vec::new();
        for (side, y) in [(0, -1.), (1, -1.), (1, 1.), (0, 1.)] {
            let angle = std::f64::consts::TAU * (segment + side) as f64 / 16.;
            let (x, z) = angle.sin_cos();
            let u = if segment < 8 {
                0.05 + 0.05 * (segment + side) as f64
            } else {
                0.95 - 0.05 * (segment + side - 8) as f64
            };
            let index = segment * 4 + indices.len() + 1;
            indices.push(index);
            obj.push_str(&format!(
                "v {x} {y} {z}\nvt {u} {}\nvn {x} 0 {z}\n",
                (y + 1.) * 0.5
            ));
        }
        let [a, b, c, d] = indices.as_slice() else {
            unreachable!()
        };
        obj.push_str(&format!(
            "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}\nf {a}/{a}/{a} {c}/{c}/{c} {d}/{d}/{d}\n"
        ));
    }
    let mut base = AssetProject::new(
        mesh::from_obj(obj.as_bytes(), "smooth cylinder with split atlas").unwrap(),
        [256, 16],
    )
    .unwrap();
    let samples: Vec<f32> = (0..8)
        .flat_map(|y| {
            (0..8).flat_map(move |x| [(x as f32 + 0.5) / 8., (y as f32 + 0.5) / 8., 0.3, 1.])
        })
        .collect();
    let bytes = sampling::encode_map(
        &Pixels::new(8, 8, 4, samples).unwrap(),
        Channel::BaseColor,
        &|| false,
    )
    .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    base.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Known aligned colour/data gradient".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let neutral = image(&mut base, [0.5, 0.5, 1., 1.], Channel::Normal);
    let decode = |v: f64| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let encode = |v: f64| {
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    // Independent bilinear reference over texel centres with explicit wrapping.
    let reference = |uv: glam::DVec2, colour: bool| {
        let position = glam::DVec2::new(uv.x, 1. - uv.y) * 8. - glam::DVec2::splat(0.5);
        let low = position.floor();
        let fraction = position - low;
        let mut sum = DVec3::ZERO;
        for dy in 0..2 {
            for dx in 0..2 {
                let x = (low.x as i32 + dx).rem_euclid(8);
                let y = (low.y as i32 + dy).rem_euclid(8);
                let mut value =
                    DVec3::new((x as f64 + 0.5) / 8., (y as f64 + 0.5) / 8., 0.3_f32 as f64);
                if colour {
                    value = DVec3::new(decode(value.x), decode(value.y), decode(value.z));
                }
                sum += value
                    * (if dx == 0 { 1. - fraction.x } else { fraction.x })
                    * (if dy == 0 { 1. - fraction.y } else { fraction.y });
            }
        }
        sum
    };
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for triplanar in [false, true] {
        let mut project = base.clone();
        let transform = Transform {
            origin: [0.; 3],
            rotation_degrees: [0.; 3],
            tile_size: [2.; 3],
        };
        let height = HeightTransfer {
            scale_metres: 0.004,
            midlevel: 0.25,
        };
        let mapping = if triplanar {
            Mapping::Triplanar {
                transform,
                blend_sharpness: 4.,
                height,
            }
        } else {
            Mapping::ObjectPlanar {
                axis: Axis::Z,
                transform,
                height,
            }
        };
        let mut layer = MaterialLayer::new(
            2,
            "Continuous cylinder material",
            MaterialOperation::Projection {
                mapping,
                images: [
                    (Channel::BaseColor, key.clone()),
                    (Channel::Roughness, key.clone()),
                    (Channel::Height, key.clone()),
                    (Channel::Normal, neutral.clone()),
                ]
                .into(),
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
                repeat: true,
            },
        );
        layer.channels = [
            Channel::BaseColor,
            Channel::Roughness,
            Channel::Height,
            Channel::Normal,
        ]
        .map(|c| (c, [1.; 4]))
        .into();
        project.texture_sets[0].layers = vec![layer];
        let maps = evaluator
            .evaluate_source_window(
                &project,
                1,
                [256, 16],
                [0, 0, 256, 16],
                &Channel::ALL,
                &|| false,
            )
            .unwrap();
        let derived = evaluator
            .evaluate_set(&project, 1, [256, 16], &|| false)
            .unwrap();
        for segment in 0..16 {
            let low_u = if segment < 8 {
                0.05 + 0.05 * segment as f64
            } else {
                0.95 - 0.05 * (segment - 8) as f64
            };
            let uv_sign = if segment < 8 { 1. } else { -1. };
            let x = ((low_u + uv_sign * 0.025) * 256.).floor() as usize;
            let u = (x as f64 + 0.5) / 256.;
            let fraction = (u - low_u) / (uv_sign * 0.05);
            let a = std::f64::consts::TAU * segment as f64 / 16.;
            let b = std::f64::consts::TAU * (segment + 1) as f64 / 16.;
            let point = DVec3::new(
                a.sin() * (1. - fraction) + b.sin() * fraction,
                -0.0625,
                a.cos() * (1. - fraction) + b.cos() * fraction,
            );
            let normal = DVec3::new(point.x, 0., point.z).normalize();
            let weights = if triplanar {
                normal.abs().powf(4.)
            } else {
                DVec3::Z
            };
            let weights = weights / weights.element_sum();
            let mut expected_colour = DVec3::ZERO;
            let mut expected_data = 0.;
            for axis in 0..3 {
                let sign = if normal[axis] < 0. { -1. } else { 1. };
                let uv = glam::DVec2::new(point[(axis + 1) % 3] * sign, point[(axis + 2) % 3])
                    * 0.5
                    + glam::DVec2::splat(0.5);
                expected_colour += reference(uv, true) * weights[axis];
                expected_data += reference(uv, false).x * weights[axis];
            }
            let offset = (8 * 256 + x) * 4;
            let actual = &maps.maps[&Channel::BaseColor].data[offset..offset + 3];
            let expected = [
                encode(expected_colour.x),
                encode(expected_colour.y),
                encode(expected_colour.z),
            ];
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (*a as f64 - b).abs() < 4e-5),
                "colour mode={triplanar},sector={segment}: {actual:?}/{expected:?}"
            );
            assert!(
                (maps.maps[&Channel::Roughness].data[offset] as f64 - expected_data).abs() < 4e-5,
                "roughness sector={segment}"
            );
            assert!(
                (maps.maps[&Channel::Height].data[offset] as f64 - (expected_data - 0.25) * 0.004)
                    .abs()
                    < 2e-7,
                "physicalheight sector={segment}"
            );
            assert!(
                maps.maps[&Channel::Normal].data[offset..offset + 3]
                    .iter()
                    .zip([0.5, 0.5, 1.])
                    .all(|(a, b)| (*a - b).abs() < 4e-5),
                "neutral across curved chart sector={segment}"
            );
            // Independent physical metric from this known cylinder strip. The
            // atlas's second half is mirrored, so actual renderer T reverses.
            let du = DVec3::new(b.sin() - a.sin(), 0., b.cos() - a.cos()) / (uv_sign * 0.05);
            let tangent = DVec3::new(normal.z, 0., -normal.x) * uv_sign;
            let height_map = &maps.maps[&Channel::Height].data;
            let dhdu = (height_map[offset + 4] - height_map[offset - 4]) as f64 * 128.;
            let dhdv = (height_map[offset - 256 * 4] - height_map[offset + 256 * 4]) as f64 * 8.;
            let relief = DVec3::new(-dhdu / du.dot(tangent), -dhdv / 2., 1.).normalize() * 0.5
                + DVec3::splat(0.5);
            assert!(
                derived.maps[&Channel::Normal].data[offset..offset + 3]
                    .iter()
                    .zip(relief.to_array())
                    .all(|(a, b)| (*a as f64 - b).abs() < 5e-5),
                "height normal metric mode={triplanar} mirrored={} sector={segment}",
                uv_sign < 0.
            );
        }
    }
}
