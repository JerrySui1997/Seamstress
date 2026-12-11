use texture_workshop::{
    asset::{evaluator::GpuEvaluator, *},
    gpu::GpuContext,
};

fn context() -> GpuContext {
    GpuContext::headless().expect("hardware GPU required for compositor acceptance")
}

#[test]
fn two_4k_png16_sources_keep_precise_samples_after_large_image_offsets() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let mut p = project();
    let code = |x: u32, y: u32| 35000 + (x % 127) as u16 * 7 + (y % 64) as u16 * 3;
    for (key, varied) in [("colour4k", false), ("roughness4k", true)] {
        let input = image::ImageBuffer::from_fn(4096, 4096, |x, y| {
            image::Rgba(if varied {
                [code(x, y), 23001, 41003, 65535]
            } else {
                [16001, 24003, 32007, 65535]
            })
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba16(input)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let bytes = bytes.into_inner();
        p.resources.insert(
            key.into(),
            Arc::new(Resource {
                name: key.into(),
                sha256: format!("{:x}", Sha256::digest(&bytes)),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
    }
    let projection = |channel, key: &str| MaterialOperation::Projection {
        mapping: Default::default(),
        images: [(channel, key.into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    let mut colour = MaterialLayer::new(3, "4K colour", projection(Channel::BaseColor, "colour4k"));
    colour.channels = [(Channel::BaseColor, [1.; 4])].into();
    // One selection entry makes the second large image's pixel offset odd and
    // above 2^24, where numeric f32 headers would silently move it by one texel.
    p.selections.push(Selection {
        id: 2,
        name: "odd metadata prefix".into(),
        mesh_hash: p.mesh.sha256.clone(),
        triangles: vec![0],
    });
    colour.mask.selection = Some(2);
    let mut roughness = MaterialLayer::new(
        4,
        "4K roughness",
        projection(Channel::Roughness, "roughness4k"),
    );
    roughness.channels = [(Channel::Roughness, [1.; 4])].into();
    p.texture_sets[0].layers = vec![colour, roughness];
    let gpu = context();
    let capacity = gpu.device.limits().max_storage_buffer_binding_size;
    println!(
        "Actual material storage binding capacity: {} MiB",
        capacity / 1024 / 1024
    );
    let result = GpuEvaluator::new(gpu)
        .unwrap()
        .evaluate_set(&p, 1, [63, 31], &|| false);
    if capacity < 513 * 1024 * 1024 {
        let Err(error) = result else {
            panic!("over-capacity resources were accepted")
        };
        assert!(error.contains("capacity"), "{error}");
        return;
    }
    let result = result.unwrap();
    assert!((result.maps[&Channel::BaseColor].pixel(56, 27)[0] - 16001. / 65535.).abs() < 0.000002);
    for (x, y) in [(0, 0), (15, 9), (32, 17), (62, 30)] {
        let sx = (x as f64 + 0.5) * 4096. / 63. - 0.5;
        let sy = (y as f64 + 0.5) * 4096. / 31. - 0.5;
        let mut expected = 0.;
        for (dx, wx) in [(0, 1. - sx.fract()), (1, sx.fract())] {
            for (dy, wy) in [(0, 1. - sy.fract()), (1, sy.fract())] {
                expected +=
                    code(sx.floor() as u32 + dx, sy.floor() as u32 + dy) as f64 / 65535. * wx * wy;
            }
        }
        assert!(
            (result.maps[&Channel::Roughness].pixel(x, y)[0] as f64 - expected).abs() < 0.000005,
            "sample {x},{y}"
        );
    }
}
fn evaluator() -> std::sync::MutexGuard<'static, GpuEvaluator> {
    static EVALUATOR: std::sync::OnceLock<std::sync::Mutex<GpuEvaluator>> =
        std::sync::OnceLock::new();
    EVALUATOR
        .get_or_init(|| std::sync::Mutex::new(GpuEvaluator::new(context()).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
fn project() -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "quad").unwrap();
    AssetProject::new(mesh, [32, 16]).unwrap()
}
fn fill(id: u64, value: f32) -> MaterialLayer {
    let mut layer = MaterialLayer::new(id, "fill", MaterialOperation::Fill);
    layer.channels = [(Channel::BaseColor, [value, value, value, 1.])].into();
    layer
}
#[test]
fn paint_protection_clips_faces_and_empty_masks_without_editing_layer_masks() {
    use texture_workshop::asset::protection::StrokeProtection;
    let mut p = project();
    let mut stroke: Stroke = serde_json::from_value(serde_json::json!({
        "evaluator_version":2,"reference_resolution":[32,16],"mode":"paint",
        "brush":Brush::default(),"path":{"space":"uv_polygon","points":[[0,0],[1,0],[1,1],[0,1]]}
    }))
    .unwrap();
    stroke.brush.channels = [(Channel::BaseColor, [1.; 4])].into();
    let mut gpu = evaluator();
    for (triangles, inverted, expected) in [
        (Some(vec![0]), false, [0., 1.]),
        (Some(vec![0]), true, [1., 0.]),
        (Some(vec![]), false, [0., 0.]),
        (Some(vec![]), true, [1., 1.]),
        (None, false, [1., 1.]),
        (None, true, [0., 0.]),
    ] {
        stroke.protection = Some(StrokeProtection {
            excluded_parts: vec![],
            excluded_faces: vec![],
            mesh_hash: p.mesh.sha256.clone(),
            triangles,
            image: None,
            inverted,
        });
        p.texture_sets[0].layers = vec![
            fill(2, 0.),
            MaterialLayer::new(
                3,
                "protected",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![stroke.clone()],
                },
            ),
        ];
        let result = gpu.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
        let colour = &result.maps[&Channel::BaseColor];
        for ((x, y), value) in [(4, 2), (27, 13)].into_iter().zip(expected) {
            assert!(
                (colour.pixel(x, y)[0] - value).abs() < 0.0001,
                "{x},{y}: {:?}, expected {value}",
                colour.pixel(x, y)
            );
        }
        assert_eq!(p.texture_sets[0].layers[1].mask, Mask::default());
    }
}
#[test]
fn paint_protection_samples_linear_mask_red_and_invalidates_changed_image_bytes() {
    let mut project = project();
    let mut stroke:Stroke=serde_json::from_value(serde_json::json!({"evaluator_version":2,
        "reference_resolution":[32,16],"mode":"paint","brush":Brush::default(),
        "path":{"space":"uv_polygon","points":[[0,0],[1,0],[1,1],[0,1]]},
        "protection":{"mesh_hash":project.mesh.sha256,"triangles":null,"image":"quick-mask","inverted":false}})).unwrap();
    stroke.brush.channels = [(Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers = vec![
        fill(2, 0.),
        MaterialLayer::new(
            3,
            "image protected",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![stroke],
            },
        ),
    ];
    let mut gpu = evaluator();
    for red in [0u8, 128, 255, 0] {
        resource(
            &mut project,
            "quick-mask",
            image::RgbaImage::from_pixel(8, 8, image::Rgba([red, 255 - red, 255, 255])),
        );
        let linear = f32::from(red) / 255.;
        let expected = if linear <= 0.0031308 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1. / 2.4) - 0.055
        };
        let result = gpu.evaluate_set(&project, 1, [32, 16], &|| false).unwrap();
        assert!((result.maps[&Channel::BaseColor].pixel(16, 8)[0] - expected).abs() < 0.0001);
    }
}
#[test]
fn paint_protection_excludes_parts_and_faces_before_mask_inversion() {
    use texture_workshop::asset::protection::StrokeProtection;
    let mut project = project();
    let part = project.mesh.triangles[0].part;
    let mut stroke: Stroke = serde_json::from_value(serde_json::json!({"evaluator_version":2,
        "reference_resolution":[32,16],"mode":"paint","brush":Brush::default(),
        "path":{"space":"uv_polygon","points":[[0,0],[1,0],[1,1],[0,1]]}}))
    .unwrap();
    stroke.brush.channels = [(Channel::BaseColor, [1.; 4])].into();
    let mut gpu = evaluator();
    for (excluded_parts, excluded_faces, inverted, expected) in [
        (vec![part], vec![], false, [0., 0.]),
        (vec![part], vec![], true, [0., 0.]),
        (vec![], vec![0], false, [1., 0.]),
        (vec![], vec![1], false, [0., 1.]),
        (vec![], vec![], false, [1., 1.]),
    ] {
        stroke.protection = Some(StrokeProtection {
            mesh_hash: project.mesh.sha256.clone(),
            triangles: None,
            image: None,
            inverted,
            excluded_parts,
            excluded_faces,
        });
        project.texture_sets[0].layers = vec![
            fill(2, 0.),
            MaterialLayer::new(
                3,
                "excluded",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![stroke.clone()],
                },
            ),
        ];
        let result = gpu.evaluate_set(&project, 1, [32, 16], &|| false).unwrap();
        for ((x, y), value) in [(4, 2), (27, 13)].into_iter().zip(expected) {
            assert!((result.maps[&Channel::BaseColor].pixel(x, y)[0] - value).abs() < 0.0001);
        }
    }
}
#[test]
fn fill_linear_blend_and_channel_isolation_non_square() {
    let mut p = project();
    p.texture_sets[0].layers = vec![fill(2, 0.), fill(3, 1.)];
    p.texture_sets[0].layers[1].opacity = 0.5;
    let result = GpuEvaluator::new(context())
        .unwrap()
        .evaluate_set(&p, 1, [259, 17], &|| false)
        .unwrap();
    let color = &result.maps[&Channel::BaseColor];
    assert_eq!((color.width, color.height), (259, 17));
    assert!((color.pixel(258, 16)[0] - 0.735357).abs() < 0.0001);
    assert!((result.maps[&Channel::Roughness].pixel(0, 0)[0] - 0.65).abs() < 0.0001);
    assert_eq!(
        result.maps[&Channel::Normal].pixel(0, 0),
        &[0.5, 0.5, 1., 1.]
    );
}
#[test]
fn exposure_adjustment_changes_existing_colour_without_changing_data() {
    let mut p = project();
    let mut adjustment = MaterialLayer::new(
        3,
        "one stop darker",
        MaterialOperation::Adjustment {
            exposure: -1.,
            saturation: 1.,
        },
    );
    adjustment.channels = [(Channel::BaseColor, [1.; 4])].into();
    p.texture_sets[0].layers = vec![fill(2, 0.8), adjustment];
    let result = evaluator()
        .evaluate_set(&p, 1, [32, 16], &|| false)
        .unwrap();
    // A stop halves linear radiance; the material output is encoded sRGB.
    let linear = ((0.8_f32 + 0.055) / 1.055).powf(2.4) / 2.;
    let expected = 1.055 * linear.powf(1. / 2.4) - 0.055;
    for x in [0, 16, 31] {
        let actual = result.maps[&Channel::BaseColor].pixel(x, 8)[0];
        assert!(
            (actual - expected).abs() < 0.00001,
            "{actual} != {expected}"
        );
        assert_eq!(result.maps[&Channel::Roughness].pixel(x, 8)[0], 0.65);
    }
}
#[test]
fn adjustment_preserves_partial_group_coverage_and_later_layers() {
    let mut p = project();
    let mut group = MaterialLayer::new(3, "isolated group", MaterialOperation::Group);
    group.channels = [(Channel::BaseColor, [1.; 4])].into();
    group.opacity = 0.5;
    let mut pigment = fill(4, 1.);
    pigment.parent = Some(3);
    pigment.opacity = 0.25;
    let mut adjustment = MaterialLayer::new(
        5,
        "darken within group",
        MaterialOperation::Adjustment {
            exposure: -1.,
            saturation: 1.,
        },
    );
    adjustment.channels = [(Channel::BaseColor, [1.; 4])].into();
    adjustment.parent = Some(3);
    p.texture_sets[0].layers = vec![fill(2, 0.), group, pigment, adjustment];
    let result = evaluator()
        .evaluate_set(&p, 1, [32, 16], &|| false)
        .unwrap();
    // White pigment covers 1/4 of its isolated group, then the group contributes
    // 1/2. A one-stop adjustment changes its radiance, not either coverage.
    let expected = 1.055 * (0.25_f32 * 0.5 * 0.5).powf(1. / 2.4) - 0.055;
    assert!((result.maps[&Channel::BaseColor].pixel(16, 8)[0] - expected).abs() < 0.00001);
    p.texture_sets[0].layers.push(fill(6, 0.3));
    let result = evaluator()
        .evaluate_set(&p, 1, [32, 16], &|| false)
        .unwrap();
    assert!((result.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.3).abs() < 0.00001);
}
#[test]
fn saturation_adjustment_respects_uv_mask_opacity_and_channel_selection() {
    let mut p = project();
    let mut ground = fill(2, 0.8);
    ground
        .channels
        .insert(Channel::BaseColor, [0.8, 0.4, 0.2, 1.]);
    ground
        .channels
        .insert(Channel::Emission, [0.2, 0.6, 0.9, 1.]);
    let mut adjustment = MaterialLayer::new(
        3,
        "half strength desaturation on right",
        MaterialOperation::Adjustment {
            exposure: 0.,
            saturation: 0.,
        },
    );
    adjustment.channels = [(Channel::BaseColor, [1.; 4])].into();
    adjustment.opacity = 0.5;
    let mut mask = stroke(PaintMode::Paint, 1.);
    mask.brush.channels = [(Channel::BaseColor, [0., 0., 0., 1.])].into();
    mask.path = StrokePath::UvPolygon {
        points: vec![[0.5, 0.], [1., 0.], [1., 1.], [0.5, 1.]],
    };
    adjustment.mask.strokes = vec![mask];
    adjustment.mask.inverted = true;
    p.texture_sets[0].layers = vec![ground, adjustment];
    let result = evaluator()
        .evaluate_set(&p, 1, [32, 16], &|| false)
        .unwrap();
    let decode = |v: f32| ((v + 0.055) / 1.055).powf(2.4);
    let luminance = decode(0.8) * 0.2126 + decode(0.4) * 0.7152 + decode(0.2) * 0.0722;
    for (i, input) in [0.8, 0.4, 0.2].into_iter().enumerate() {
        let expected = 1.055 * ((decode(input) + luminance) * 0.5).powf(1. / 2.4) - 0.055;
        assert!((result.maps[&Channel::BaseColor].pixel(24, 8)[i] - expected).abs() < 0.00001);
        assert!((result.maps[&Channel::BaseColor].pixel(8, 8)[i] - input).abs() < 0.00001);
        assert!(
            (result.maps[&Channel::Emission].pixel(24, 8)[i] - [0.2, 0.6, 0.9][i]).abs() < 0.00001
        );
    }
}
fn stroke(mode: PaintMode, pressure: f32) -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 1,
        reference_resolution: [32, 16],
        mode,
        brush: Brush {
            radius: 5.,
            hardness: 1.,
            channels: [(Channel::BaseColor, [1., 0., 0., 1.])].into(),
            ..Brush::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, pressure]],
        },
        clone_offset: [0.; 2],
    }
}

#[test]
fn filled_polygon_paints_erases_and_masks_non_square_maps() {
    let mut p = project();
    let mut polygon = stroke(PaintMode::Paint, 1.);
    polygon.path = StrokePath::UvPolygon {
        points: vec![[0., 0.], [1., 0.], [0., 1.]],
    };
    let mut layer = fill(2, 0.);
    layer.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![polygon.clone()],
    };
    p.texture_sets[0].layers.push(layer);
    let mut e = evaluator();
    let painted = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    // UV has lower-left origin; opposite corners must have different coverage.
    assert!(painted.maps[&Channel::BaseColor].pixel(2, 13)[0] > 0.99);
    assert!((painted.maps[&Channel::BaseColor].pixel(29, 2)[0] - 0.5).abs() < 0.001);
    assert!((painted.maps[&Channel::Roughness].pixel(2, 13)[0] - 0.65).abs() < 0.001);
    polygon.mode = PaintMode::Erase;
    if let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation {
        strokes.push(polygon.clone());
    }
    let erased = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((erased.maps[&Channel::BaseColor].pixel(2, 13)[0] - 0.5).abs() < 0.001);
    polygon.mode = PaintMode::Paint;
    polygon
        .brush
        .channels
        .insert(Channel::BaseColor, [0., 0., 0., 1.]);
    let mut masked = fill(2, 1.);
    masked.mask.strokes.push(polygon);
    p.texture_sets[0].layers = vec![masked];
    let result = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((result.maps[&Channel::BaseColor].pixel(2, 13)[0] - 0.5).abs() < 0.001);
    assert!(result.maps[&Channel::BaseColor].pixel(29, 2)[0] > 0.99);
    p.texture_sets[0].layers[0].mask.inverted = true;
    let inverted = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!(inverted.maps[&Channel::BaseColor].pixel(2, 13)[0] > 0.99);
    assert!((inverted.maps[&Channel::BaseColor].pixel(29, 2)[0] - 0.5).abs() < 0.001);
}

#[test]
fn polygon_clone_and_incremental_replay_match_expected() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    p.texture_sets[0].resolution = [259, 131];
    let mut source = stroke(PaintMode::Paint, 1.);
    source.path = StrokePath::UvPolygon {
        points: vec![[0.05, 0.1], [0.35, 0.1], [0.05, 0.5]],
    };
    p.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "Polygon",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![source.clone()],
        },
    ));
    let mut e = evaluator();
    let mut cache = PreviewCache::default();
    cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    source.path = StrokePath::UvPolygon {
        points: vec![[0.10, 0.15], [0.40, 0.15], [0.10, 0.55]],
    };
    let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation
    else {
        unreachable!()
    };
    strokes[0] = source;
    let actual = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert_eq!(
        actual[&1].maps,
        e.evaluate_set(&p, 1, [259, 131], &|| false).unwrap().maps
    );
    let mut clone = stroke(PaintMode::Clone, 1.);
    clone.path = StrokePath::UvPolygon {
        points: vec![[0.60, 0.15], [0.90, 0.15], [0.60, 0.55]],
    };
    clone.clone_offset = [-0.5, 0.];
    let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation
    else {
        unreachable!()
    };
    strokes.push(clone);
    let cloned = e.evaluate_set(&p, 1, [259, 131], &|| false).unwrap();
    let color = &cloned.maps[&Channel::BaseColor];
    assert!(color.pixel(168, 104)[0] > 0.99);
    assert!(color.pixel(168, 104)[1] < 0.01);
}
#[test]
fn paint_erase_pressure_and_deterministic_replay() {
    let mut p = project();
    let mut layer = fill(2, 0.);
    layer.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![stroke(PaintMode::Paint, 1.), stroke(PaintMode::Erase, 0.5)],
    };
    p.texture_sets[0].layers.push(layer);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(a.maps, b.maps);
    let center = a.maps[&Channel::BaseColor].pixel(16, 8);
    assert!(center[0] > 0.5 && center[0] < 1.);
    assert!(center[1] < 0.5);
}
#[test]
fn group_mask_and_cancellation() {
    let mut p = project();
    let mut group = fill(2, 0.);
    group.operation = MaterialOperation::Group;
    group.opacity = 0.5;
    let mut child = fill(3, 1.);
    child.parent = Some(2);
    p.texture_sets[0].layers = vec![group, child];
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((a.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.801881).abs() < 0.001);
    assert!(e.evaluate_set(&p, 1, [32, 16], &|| true).is_err());
    p.texture_sets[0].layers[0].mask.inverted = true;
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((b.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.5).abs() < 0.001);
}

#[test]
fn clone_uses_immutable_pre_stroke_snapshot() {
    let mut p = project();
    let mut first = stroke(PaintMode::Paint, 1.);
    first.path = StrokePath::Uv {
        points: vec![[0.25, 0.5, 1.]],
    };
    first.brush.radius = 3.;
    let mut clone = stroke(PaintMode::Clone, 1.);
    clone.path = StrokePath::Uv {
        points: vec![[0.75, 0.5, 1.]],
    };
    clone.clone_offset = [-0.5, 0.];
    clone.brush.radius = 3.;
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![first, clone],
    };
    p.texture_sets[0].layers.push(l);
    let a = GpuEvaluator::new(context())
        .unwrap()
        .evaluate_set(&p, 1, [32, 16], &|| false)
        .unwrap();
    assert!(a.maps[&Channel::BaseColor].pixel(24, 8)[0] > 0.99);
    assert!(a.maps[&Channel::BaseColor].pixel(24, 8)[1] < 0.01);
    assert!((a.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.5).abs() < 0.001);
}
fn resource(p: &mut AssetProject, key: &str, image: image::RgbaImage) {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    p.resources.insert(
        key.into(),
        std::sync::Arc::new(Resource {
            name: key.into(),
            sha256: key.into(),
            provenance: None,
            bytes: std::sync::Arc::new(bytes.into_inner()),
        }),
    );
}

#[test]
fn convert_to_paint_matches_projection_and_edits_its_pixels() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    use texture_workshop::{document::Document, session::EditorSession};

    let mut project = project();
    let mut add_resource = |label: &str, bytes: Vec<u8>| {
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: label.into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        key
    };
    let png = |left: [u8; 4], right: [u8; 4]| {
        let image =
            image::RgbaImage::from_fn(16, 16, |x, _| image::Rgba(if x < 8 { left } else { right }));
        let mut output = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        output.into_inner()
    };
    let color = add_resource("Cutout", png([248, 4, 23, 255], [30, 255, 180, 0]));
    let normal = add_resource("Normal", png([129, 200, 240, 255], [129, 200, 240, 255]));
    let mask = add_resource("Mask", png([230; 4], [230; 4]));
    let height = texture_workshop::pixels::Pixels {
        width: 2,
        height: 1,
        channels: 4,
        bits: 32,
        data: vec![-0.01, 0., 0., 1., 0.003, 0., 0., 1.],
    };
    let height = add_resource(
        "Height",
        sampling::encode_map(&height, Channel::Height, &|| false).unwrap(),
    );
    let mut layer = MaterialLayer::new(
        3,
        "Texture",
        MaterialOperation::Projection {
            images: [
                (Channel::BaseColor, color.clone()),
                (Channel::Normal, normal),
                (Channel::Height, height),
            ]
            .into(),
            mapping: Default::default(),
            offset: [0.02, 0.04],
            scale: [0.91, 0.79],
            rotation: 0.17,
            repeat: true,
        },
    );
    layer.channels = [
        (Channel::BaseColor, [1.; 4]),
        (Channel::Normal, [1.; 4]),
        (Channel::Height, [1.; 4]),
    ]
    .into();
    layer.mask.image = Some(mask.clone());
    layer.opacity = 0.94;
    layer.effects.push(effects::LayerEffect {
        id: 4,
        name: "Brightness".into(),
        enabled: true,
        opacity: 1.,
        channels: [Channel::BaseColor].into(),
        operation: effects::EffectOperation::Contrast {
            brightness: 0.04,
            contrast: 1.,
            pivot: 0.5,
        },
    });
    project.texture_sets[0].layers = vec![fill(2, 0.1), layer.clone()];
    let context = context();
    let mut gpu = GpuEvaluator::new(context.clone()).unwrap();
    let size = [32, 16];
    let before = gpu.evaluate_set(&project, 1, size, &|| false).unwrap();
    let mut document = Document::default();
    document.set_asset(project.clone()).unwrap();
    let mut session = EditorSession::new(document);
    let root = std::env::current_dir().unwrap();
    let mut request = json!({"expected_revision":0,"session_id":session.session_id,"request_id":"convert-texture",
        "texture_set_id":1,"layer_id":3});
    request["expected_revision"] = json!(1);
    assert!(
        session
            .command("asset.layer.convert_to_paint", request.clone(), &root)
            .is_err()
    );
    request["request_id"] = json!("convert-texture-current");
    request["expected_revision"] = json!(0);
    let result = session
        .command("asset.layer.convert_to_paint", request.clone(), &root)
        .unwrap();
    assert_eq!(result["base_resolution"], json!(size));
    assert_eq!(
        session
            .command("asset.layer.convert_to_paint", request, &root)
            .unwrap(),
        result
    );
    assert_eq!(session.history.counts(), (1, 0));
    let converted = session.document.asset.as_ref().unwrap().clone();
    let target = converted.layer(1, 3).unwrap();
    assert!(
        matches!(&target.operation, MaterialOperation::Paint { base: Some(_), strokes } if strokes.is_empty())
    );
    let mut expected = layer.clone();
    expected.operation = target.operation.clone();
    assert_eq!(*target, expected);
    let after = gpu.evaluate_set(&converted, 1, size, &|| false).unwrap();
    for channel in Channel::ALL {
        for (a, b) in before.maps[&channel]
            .data
            .iter()
            .zip(&after.maps[&channel].data)
        {
            assert!((a - b).abs() < 3e-6, "{}: {a} vs {b}", channel.key());
        }
    }
    assert!(after.maps[&Channel::Height].pixel(8, 8)[0] < 0.);
    assert_eq!(
        resources::image_uses(&converted, &color, 0, 1, &|| false)
            .unwrap()
            .total_uses,
        1
    );
    let original_image = &converted.resources[&color];
    assert!(Arc::ptr_eq(original_image, &project.resources[&color]));
    let mut linked = (*converted).clone();
    let mut other_projection = layer.clone();
    other_projection.id = 5;
    other_projection.enabled = false;
    linked.texture_sets[0].layers.push(other_projection);
    let replacement = resources::replacement_candidate(&linked, &color, &mask, &|| false).unwrap();
    assert_eq!(replacement.replaced_uses, 1);
    assert_eq!(
        replacement.project.unwrap().layer(1, 3).unwrap().operation,
        target.operation
    );
    session
        .command("history.undo", json!({"expected_revision":1}), &root)
        .unwrap();
    assert_eq!(
        session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap(),
        &layer
    );
    session
        .command("history.redo", json!({"expected_revision":2}), &root)
        .unwrap();
    let mut erase = stroke(PaintMode::Erase, 1.);
    erase.path = StrokePath::Uv {
        points: vec![[8.5 / 32., 1. - 8.5 / 16., 1.]],
    };
    let mut clone = stroke(PaintMode::Clone, 1.);
    clone.path = StrokePath::Uv {
        points: vec![[25.5 / 32., 1. - 8.5 / 16., 1.]],
    };
    clone.clone_offset = [-18. / 32., 0.];
    for (revision, mark) in [(3, clone), (4, erase)] {
        session
            .command(
                "paint.stroke",
                json!({"expected_revision":revision,"texture_set_id":1,"layer_id":3,"stroke":mark}),
                &root,
            )
            .unwrap();
    }
    let archive = archive::encode(&session.document).unwrap();
    let reopened = archive::decode(&archive).unwrap();
    assert_eq!(
        archive::project_version(reopened.asset.as_ref().unwrap()),
        10
    );
    let painted = gpu
        .evaluate_set(reopened.asset.as_ref().unwrap(), 1, size, &|| false)
        .unwrap();
    let map = &painted.maps[&Channel::BaseColor];
    assert!((map.pixel(8, 8)[0] - 0.1).abs() < 0.001);
    assert!((map.pixel(25, 8)[0] - before.maps[&Channel::BaseColor].pixel(7, 8)[0]).abs() < 0.001);
    let resident = gpu
        .evaluate_resident(reopened.asset.as_ref().unwrap(), 1, 1, &|| false)
        .unwrap();
    let rendered = evaluator::resident::ResidentReadback::new(context)
        .request(Arc::new(resident), 1, &[Channel::BaseColor], [0, 0, 32, 16])
        .unwrap()
        .wait(std::time::Duration::from_secs(30))
        .unwrap();
    assert_eq!(rendered.maps[&Channel::BaseColor].data, map.data);
}

#[test]
fn convert_to_paint_resampling_cannot_reveal_unsampled_texture_at_uv_border() {
    let mut project = project();
    resource(&mut project, "edge", image::RgbaImage::from_pixel(8, 8, image::Rgba([255; 4])));
    let base = PaintBase {
        resolution: [32, 16],
        images: [(Channel::BaseColor, "edge".into())].into(),
        offset: [-0.5, 0.],
        scale: [0.01, 1.],
        rotation: 0.,
        repeat: false,
    };
    let projection = MaterialOperation::Projection {
        images: base.images.clone(), mapping: Default::default(), offset: base.offset,
        scale: base.scale, rotation: base.rotation, repeat: base.repeat,
    };
    let mut texture = fill(3, 1.);
    texture.operation = projection;
    project.texture_sets[0].layers = vec![fill(2, 0.), texture];
    let mut gpu = evaluator();
    let wide = [128, 16];
    let live = gpu.evaluate_set(&project, 1, wide, &|| false).unwrap();
    assert!(live.maps[&Channel::BaseColor].pixel(0, 8)[0] > 0.99);
    project.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
        strokes: vec![], base: Some(base),
    };
    let converted = gpu.evaluate_set(&project, 1, wide, &|| false).unwrap();
    assert!(converted.maps[&Channel::BaseColor].pixel(0, 8)[0] < 0.001);
}

#[test]
fn continuous_rgb16_projection_and_surface_paint_do_not_reveal_triangulation() {
    use sha2::{Digest, Sha256};
    use std::{fmt::Write, sync::Arc};
    let input = image::ImageBuffer::from_fn(512, 64, |x, y| {
        image::Rgba([20000 + x as u16 * 7, 30000 + y as u16 * 11, 40000, 65535])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba16(input)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let bytes = bytes.into_inner();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let mut evaluator = evaluator();
    for painted in [false, true] {
        let mut reference: Option<Vec<f32>> = None;
        for (nx, ny, alternate) in [(1, 1, false), (1, 1, true), (16, 8, true)] {
            let mut obj = String::from("o surface\n");
            for y in 0..=ny {
                for x in 0..=nx {
                    let u = x as f32 / nx as f32;
                    let v = y as f32 / ny as f32;
                    writeln!(&mut obj, "v {u} {v} 0\nvt {u} {v}").unwrap();
                }
            }
            for y in 0..ny {
                for x in 0..nx {
                    let a = y * (nx + 1) + x + 1;
                    let b = a + 1;
                    let d = a + nx + 1;
                    let c = d + 1;
                    let triangles = if alternate {
                        [[a, b, d], [b, c, d]]
                    } else {
                        [[a, b, c], [a, c, d]]
                    };
                    for [a, b, c] in triangles {
                        writeln!(&mut obj, "f {a}/{a} {b}/{b} {c}/{c}").unwrap();
                    }
                }
            }
            let mut p = AssetProject::new(
                mesh::from_obj(obj.as_bytes(), "continuous").unwrap(),
                [512, 64],
            )
            .unwrap();
            p.resources.insert(
                hash.clone(),
                Arc::new(Resource {
                    name: "continuous16".into(),
                    sha256: hash.clone(),
                    provenance: None,
                    bytes: Arc::new(bytes.clone()),
                }),
            );
            let mut projection = fill(2, 1.);
            projection.operation = MaterialOperation::Projection {
                mapping: Default::default(),
                images: [(Channel::BaseColor, hash.clone())].into(),
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
                repeat: false,
            };
            p.texture_sets[0].layers.push(projection);
            if painted {
                let points = [0.08, 0.25, 0.5, 0.75, 0.92]
                    .into_iter()
                    .map(|x| {
                        let hit = p
                            .mesh
                            .raycast([x, 0.5, 1.], [0., 0., -1.])
                            .unwrap()
                            .unwrap();
                        SurfaceSample {
                            triangle: hit.triangle,
                            barycentric: hit.barycentric,
                            pressure: 1.,
                        }
                    })
                    .collect();
                let mut s = stroke(PaintMode::Paint, 1.);
                s.reference_resolution = [512, 64];
                s.brush.hardness = 0.35;
                s.brush.opacity = 0.65;
                s.brush.flow = 0.35;
                s.brush.spacing = 0.14;
                s.path = StrokePath::Surface {
                    mesh_hash: p.mesh.sha256.clone(),
                    points,
                    radius_world: 0.12,
                };
                let mut paint = fill(3, 1.);
                paint.operation = MaterialOperation::Paint {
                    base: None,
                    strokes: vec![s],
                };
                p.texture_sets[0].layers.push(paint);
            }
            let output = evaluator.evaluate_set(&p, 1, [512, 64], &|| false).unwrap();
            let color = &output.maps[&Channel::BaseColor];
            if !painted {
                for x in 0..512 {
                    let expected = (20000 + x * 7) as f32 / 65535.;
                    assert!(
                        (color.pixel(x, 10)[0] - expected).abs() < 1e-5,
                        "16-bit pigment must not become a small number of bands"
                    );
                    if x > 0 {
                        assert!(color.pixel(x, 10)[0] > color.pixel(x - 1, 10)[0]);
                    }
                }
            }
            if let Some(reference) = &reference {
                assert!(
                    color
                        .data
                        .iter()
                        .zip(reference)
                        .all(|(a, b)| (a - b).abs() < 2e-5),
                    "colour must not follow the triangulation (painted={painted})"
                );
            } else {
                reference = Some(color.data.clone());
            }
        }
    }
}
#[test]
fn projection_lower_left_origin_and_selection_mask() {
    let mut p = project();
    let img = image::RgbaImage::from_fn(2, 2, |_, y| {
        image::Rgba(if y == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        })
    });
    resource(&mut p, "image", img);
    let mut l = fill(3, 1.);
    l.operation = MaterialOperation::Projection {
        mapping: Default::default(),
        images: [(Channel::BaseColor, "image".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!(a.maps[&Channel::BaseColor].pixel(16, 0)[0] > 0.99);
    assert!(a.maps[&Channel::BaseColor].pixel(16, 15)[2] > 0.99);
    p.selections.push(Selection {
        id: 2,
        name: "lower triangle".into(),
        mesh_hash: p.mesh.sha256.clone(),
        triangles: vec![0],
    });
    p.texture_sets[0].layers[0].mask.selection = Some(2);
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((b.maps[&Channel::BaseColor].pixel(0, 0)[0] - 0.5).abs() < 0.001);
    assert!(b.maps[&Channel::BaseColor].pixel(31, 15)[2] > 0.99);
}
#[test]
fn cross_seam_surface_stroke_protects_opposite_normal() {
    use mesh::{MeshAsset, Triangle, Vertex};
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for (left, right, ulo, uhi, normal) in [
        (0., 0.5, 0., 0.4, 1.),
        (0.5, 1., 0.6, 1., 1.),
        (0., 1., 0.45, 0.55, -1.),
    ] {
        let start = vertices.len() as u32;
        for (pos, uv) in [
            ([left, 0., 0.], [ulo, 0.]),
            ([right, 0., 0.], [uhi, 0.]),
            ([right, 1., 0.], [uhi, 1.]),
            ([left, 1., 0.], [ulo, 1.]),
        ] {
            vertices.push(Vertex {
                position: pos,
                normal: [0., 0., normal],
                uv,
                tangent: [1., 0., 0., 1.],
            });
        }
        triangles.push(Triangle {
            vertices: [start, start + 1, start + 2],
            material: 0,
            part: 0,
        });
        triangles.push(Triangle {
            vertices: [start, start + 2, start + 3],
            material: 0,
            part: 0,
        });
    }
    let mesh = MeshAsset {
        source_topology: None,
        name: "seam fixture".into(),
        sha256: "fixture".into(),
        vertices,
        triangles,
        materials: vec!["mat".into()],
        parts: vec!["connected".into()],
    };
    let mut p = AssetProject::new(mesh, [100, 32]).unwrap();
    let mut s = stroke(PaintMode::Paint, 1.);
    s.path = StrokePath::Surface {
        mesh_hash: "fixture".into(),
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0., 0.5, 0.5],
            pressure: 1.,
        }],
        radius_world: 0.2,
    };
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![s],
    };
    p.texture_sets[0].layers.push(l);
    let a = GpuEvaluator::new(context())
        .unwrap()
        .evaluate_set(&p, 1, [100, 32], &|| false)
        .unwrap();
    let c = &a.maps[&Channel::BaseColor];
    capture("surface-seam.png", c);
    assert!(c.pixel(39, 16)[0] > 0.99, "left side of seam");
    assert!(c.pixel(60, 16)[0] > 0.99, "right side of seam");
    assert!(
        (c.pixel(50, 16)[0] - 0.5).abs() < 0.001,
        "opposite facing side"
    );
}
#[test]
fn height_normal_uses_geometry_scale_and_signed_metres() {
    let mut p = project();
    let img = image::RgbaImage::from_fn(16, 2, |x, _| {
        image::Rgba([((x as f32 / 15.) * 255.) as u8, 0, 0, 255])
    });
    resource(&mut p, "ramp", img);
    let mut l = fill(2, 0.);
    l.channels = [(Channel::Height, [0.; 4])].into();
    l.operation = MaterialOperation::Projection {
        mapping: Default::default(),
        images: [(Channel::Height, "ramp".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let n = a.maps[&Channel::Normal].pixel(16, 8);
    assert!(n[0] < 0.2);
    assert!((n[1] - 0.5).abs() < 0.001);
    let mut mesh = (*p.mesh).clone();
    for v in &mut mesh.vertices {
        v.position[0] *= 10.;
    }
    p.mesh = std::sync::Arc::new(mesh);
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!(b.maps[&Channel::Normal].pixel(16, 8)[0] > 0.4);
    let mut h = fill(3, 0.);
    h.channels = [(Channel::Height, [-0.25, -0.25, -0.25, 1.])].into();
    p.texture_sets[0].layers.push(h);
    let c = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(c.maps[&Channel::Height].pixel(16, 8)[0], -0.25);
}

#[test]
fn stroke_opacity_is_per_stroke_and_reference_resolution_is_stable() {
    let mut p = project();
    let mut s = stroke(PaintMode::Paint, 1.);
    s.brush.opacity = 0.5;
    s.brush.flow = 1.;
    s.brush.radius = 6.;
    s.path = StrokePath::Uv {
        points: vec![[0.25, 0.5, 1.], [0.75, 0.5, 1.]],
    };
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![s],
    };
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let b = e.evaluate_set(&p, 1, [64, 32], &|| false).unwrap();
    let color = a.maps[&Channel::BaseColor].pixel(16, 8);
    assert!(
        (color[0] - 0.801881).abs() < 0.001,
        "overlapping stamps must not accumulate brush opacity"
    );
    assert!((b.maps[&Channel::BaseColor].pixel(32, 16)[0] - color[0]).abs() < 0.001);
    let checks = std::cell::Cell::new(0);
    let result = e.evaluate_set(&p, 1, [520, 260], &|| {
        let n = checks.get() + 1;
        checks.set(n);
        n > 40
    });
    assert!(result.is_err());
}
#[test]
fn alpha_image_and_painted_mask_multiply_and_projection_filters_linear() {
    let mut p = project();
    resource(
        &mut p,
        "alpha",
        image::RgbaImage::from_pixel(1, 1, image::Rgba([128, 128, 128, 255])),
    );
    let mut s = stroke(PaintMode::Paint, 1.);
    s.brush.alpha = Some("alpha".into());
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![s],
    };
    let mut mask = stroke(PaintMode::Paint, 1.);
    mask.brush.channels = [(Channel::BaseColor, [0., 0., 0., 1.])].into();
    mask.brush.opacity = 0.5;
    l.mask.strokes.push(mask);
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let red = a.maps[&Channel::BaseColor].pixel(16, 8)[0];
    assert!(red > 0.67 && red < 0.68);
    let mut image = image::RgbaImage::new(2, 1);
    image.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
    image.put_pixel(1, 0, image::Rgba([255, 255, 255, 255]));
    resource(&mut p, "contrast", image);
    let mut layer = fill(3, 1.);
    layer.operation = MaterialOperation::Projection {
        mapping: Default::default(),
        images: [(Channel::BaseColor, "contrast".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers = vec![layer];
    let b = e.evaluate_set(&p, 1, [1, 1], &|| false).unwrap();
    assert!((b.maps[&Channel::BaseColor].pixel(0, 0)[0] - 0.735357).abs() < 0.001);
}
// Opt-in diagnostics go only to a caller-supplied fresh test evidence directory.
fn capture(name: &str, pixels: &texture_workshop::pixels::Pixels) {
    if let Some(root) = std::env::var_os("TEXTURE_WORKSHOP_GPU_EVIDENCE") {
        let image = image::RgbaImage::from_fn(pixels.width as u32, pixels.height as u32, |x, y| {
            let p = pixels.pixel(x as usize, y as usize);
            image::Rgba([
                (p[0].clamp(0., 1.) * 255.).round() as u8,
                (p[1].clamp(0., 1.) * 255.).round() as u8,
                (p[2].clamp(0., 1.) * 255.).round() as u8,
                255,
            ])
        });
        image::imageops::resize(
            &image,
            image.width() * 8,
            image.height() * 8,
            image::imageops::FilterType::Nearest,
        )
        .save(std::path::PathBuf::from(root).join(name))
        .unwrap();
    }
}
#[test]
fn regression_transparent_normals_preserve_destination() {
    let mut p = project();
    let empty = MaterialLayer::new(
        2,
        "empty",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    p.texture_sets[0].layers.push(empty);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(a.maps[&Channel::Normal].pixel(0, 0), &[0.5, 0.5, 1., 1.]);
    let mut s = stroke(PaintMode::Paint, 1.);
    s.brush.channels = [(Channel::Normal, [0.6, 0., 0.8, 1.])].into();
    p.texture_sets[0].layers[0].operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![s.clone()],
    };
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(b.maps[&Channel::Normal].pixel(0, 0), &[0.5, 0.5, 1., 1.]);
    assert!((b.maps[&Channel::Normal].pixel(16, 8)[0] - 0.8).abs() < 0.001);
    let mut erase = s;
    erase.mode = PaintMode::Erase;
    if let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation {
        strokes.push(erase);
    }
    let erased = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(
        erased.maps[&Channel::Normal].pixel(16, 8),
        &[0.5, 0.5, 1., 1.],
        "erased before group"
    );
    let mut group = MaterialLayer::new(3, "transparent", MaterialOperation::Group);
    group.opacity = 0.;
    p.texture_sets[0].layers.push(group);
    let c = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(c.maps[&Channel::Normal].pixel(16, 8), &[0.5, 0.5, 1., 1.]);
}
#[test]
fn regression_cutout_filter_ignores_transparent_rgb() {
    let mut p = project();
    let mut img = image::RgbaImage::new(2, 1);
    img.put_pixel(0, 0, image::Rgba([255, 255, 255, 255]));
    img.put_pixel(1, 0, image::Rgba([0, 0, 0, 0]));
    resource(&mut p, "cutout", img.clone());
    let mut l = fill(3, 1.);
    l.operation = MaterialOperation::Projection {
        mapping: Default::default(),
        images: [(Channel::BaseColor, "cutout".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers = vec![fill(2, 0.), l];
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [1, 1], &|| false).unwrap();
    assert!((a.maps[&Channel::BaseColor].pixel(0, 0)[0] - 0.735357).abs() < 0.001);
    img.put_pixel(1, 0, image::Rgba([255, 17, 203, 0]));
    resource(&mut p, "cutout", img);
    let b = e.evaluate_set(&p, 1, [1, 1], &|| false).unwrap();
    assert_eq!(a.maps, b.maps);
}
#[test]
fn regression_clone_stamp_expansion_rejected_before_dispatch() {
    let mut p = project();
    let mut long = stroke(PaintMode::Paint, 1.);
    long.brush.radius = 0.01;
    long.brush.spacing = 1.;
    long.path = StrokePath::Uv {
        points: vec![[0.2, 0.5, 1.], [0.5125, 0.5, 1.]],
    };
    let mut strokes = vec![long];
    for _ in 0..16 {
        strokes.push(stroke(PaintMode::Clone, 1.));
    }
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint {
        strokes,
        base: None,
    };
    p.texture_sets[0].layers.push(l);
    // Cancellation trips only after preflight. The old implementation reaches it
    // immediately before dispatch; a bounded implementation rejects first.
    let calls = std::cell::Cell::new(0);
    let mut e = evaluator();
    let result = e.evaluate_set(&p, 1, [1, 1], &|| {
        let n = calls.get() + 1;
        calls.set(n);
        n > 5000
    });
    let error = match result {
        Err(e) => e,
        Ok(_) => panic!("pathological clone history accepted"),
    };
    assert!(error.contains("expanded stamp work"), "{error}");
}

#[test]
fn incremental_preview_reuses_names_and_localizes_uv_edits() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    p.texture_sets[0].resolution = [769, 259];
    let mut paint = MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.channels = Channel::ALL
        .into_iter()
        .map(|c| (c, c.default_value()))
        .collect();
    p.texture_sets[0].layers.push(paint);
    let mut e = evaluator();
    let mut cache = PreviewCache::default();
    let initial = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    let full_tiles = cache.stats().tile_submissions;
    p.texture_sets[0].layers[0].name = "renamed".into();
    let unchanged = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert!(Arc::ptr_eq(&initial[&1], &unchanged[&1]));
    assert_eq!(cache.stats().tile_submissions, 0);
    let mut brush = stroke(PaintMode::Paint, 1.);
    brush.reference_resolution = [769, 259];
    brush.brush.radius = 8.;
    brush.path = StrokePath::Uv {
        points: vec![[0.332, 0.5, 1.]],
    };
    brush
        .brush
        .channels
        .insert(Channel::Height, [0.1, 0.1, 0.1, 1.]);
    if let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation {
        strokes.push(brush);
    }
    let changed = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert!(cache.stats().tile_submissions > 0 && cache.stats().tile_submissions < full_tiles);
    println!(
        "UV incremental submissions {} / full {}",
        cache.stats().tile_submissions,
        full_tiles
    );
    assert!(Arc::ptr_eq(
        &unchanged[&1].maps[&Channel::Roughness],
        &changed[&1].maps[&Channel::Roughness]
    ));
    assert_eq!(
        changed[&1].maps,
        e.evaluate_set(&p, 1, [769, 259], &|| false).unwrap().maps
    );
    if let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation {
        strokes.clear();
    }
    let restored = cache
        .evaluate(&mut e, Arc::new(p), 1024, &|| false)
        .unwrap();
    assert_eq!(restored[&1].maps, initial[&1].maps);
}

#[test]
fn incremental_fallbacks_failures_and_recovery_match_fresh_maps() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    p.texture_sets[0].resolution = [259, 19];
    p.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke(PaintMode::Paint, 1.)],
        },
    ));
    let mut e = evaluator();
    let mut cache = PreviewCache::default();
    let first = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    let before = p.clone();
    p.texture_sets[0].layers[0].opacity = 0.3;
    let calls = std::cell::Cell::new(0);
    assert!(
        cache
            .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| {
                calls.set(calls.get() + 1);
                calls.get() > 12
            })
            .is_err()
    );
    let recovered = cache
        .evaluate(&mut e, Arc::new(before.clone()), 1024, &|| false)
        .unwrap();
    assert_eq!(cache.stats().tile_submissions, 0);
    assert!(Arc::ptr_eq(&first[&1], &recovered[&1]));
    p.texture_sets[0].layers[0].opacity = f32::NAN;
    assert!(
        cache
            .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
            .is_err()
    );
    p = before;
    for step in 0..7 {
        match step {
            0 => p.texture_sets[0].layers[0]
                .mask
                .strokes
                .push(stroke(PaintMode::Erase, 1.)),
            1 => {
                if let MaterialOperation::Paint { strokes, .. } =
                    &mut p.texture_sets[0].layers[0].operation
                {
                    strokes.push(stroke(PaintMode::Clone, 1.));
                }
            }
            2 => {
                let mut group = MaterialLayer::new(3, "group", MaterialOperation::Group);
                group.opacity = 0.4;
                p.texture_sets[0].layers[0].parent = Some(3);
                p.texture_sets[0].layers.insert(0, group);
            }
            3 => p.texture_sets[0].resolution = [17, 33],
            4 => {
                resource(
                    &mut p,
                    "image",
                    image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 50, 100, 255])),
                );
                p.texture_sets[0].layers[1].mask.image = Some("image".into());
            }
            5 => resource(
                &mut p,
                "image",
                image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 50, 100, 255])),
            ),
            _ => {
                Arc::make_mut(&mut p.mesh).vertices[0].position[0] -= 0.1;
            }
        }
        let actual = cache
            .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
            .unwrap();
        let expected = e
            .evaluate_set(&p, 1, p.texture_sets[0].resolution, &|| false)
            .unwrap();
        assert_eq!(actual[&1].maps, expected.maps, "step {step}");
        assert!(
            cache.stats().retained_map_bytes
                <= texture_workshop::asset::evaluator::incremental::PREVIEW_MAP_BUDGET
        );
    }
}

#[test]
fn incremental_surface_seams_overlap_and_selection_match_full() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    // Two disjoint UV islands share a welded world edge, plus an overlapping
    // UV triangle. Small atlas regions permit a genuine localized submission.
    let mesh = Arc::make_mut(&mut p.mesh);
    for v in &mut mesh.vertices {
        v.uv[0] *= 0.25;
        v.uv[1] *= 0.25;
    }
    let mut right = mesh.vertices.clone();
    for v in &mut right {
        v.position[0] += 1.;
        v.uv[0] += 0.65;
    }
    mesh.vertices.extend(right);
    let mut triangles = mesh.triangles.clone();
    for t in &mut triangles {
        t.vertices = t.vertices.map(|i| i + 4);
    }
    mesh.triangles.extend(triangles);
    mesh.triangles.push(mesh.triangles[0].clone());
    p.texture_sets[0].resolution = [1024, 513];
    p.selections.push(Selection {
        id: 3,
        name: "unsorted".into(),
        mesh_hash: p.mesh.sha256.clone(),
        triangles: vec![3, 0, 2],
    });
    let mut paint = MaterialLayer::new(
        2,
        "surface",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.mask.selection = Some(3);
    p.texture_sets[0].layers.push(paint);
    let mut e = evaluator();
    let mut cache = PreviewCache::default();
    let baseline = cache
        .evaluate(&mut e, Arc::new(p.clone()), 2048, &|| false)
        .unwrap();
    let full = cache.stats().tile_submissions;
    let mut brush = stroke(PaintMode::Paint, 1.);
    brush.brush.size_jitter = 1.;
    brush.brush.angle_jitter = 1.;
    brush
        .brush
        .channels
        .insert(Channel::Height, [0.05, 0.05, 0.05, 1.]);
    brush.path = StrokePath::Surface {
        mesh_hash: p.mesh.sha256.clone(),
        radius_world: 0.3,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0., 0.5, 0.5],
            pressure: 1.,
        }],
    };
    for step in 0..3 {
        let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation
        else {
            unreachable!()
        };
        match step {
            0 => strokes.push(brush.clone()),
            1 => {
                let StrokePath::Surface { points, .. } = &mut strokes[0].path else {
                    unreachable!()
                };
                points[0].barycentric = [0.2, 0.4, 0.4];
            }
            _ => strokes.clear(),
        }
        let actual = cache
            .evaluate(&mut e, Arc::new(p.clone()), 2048, &|| false)
            .unwrap();
        assert!(cache.stats().tile_submissions < full);
        println!(
            "Surface step {step} submissions {} / full {full}",
            cache.stats().tile_submissions
        );
        if step == 0 {
            assert_ne!(actual[&1].maps, baseline[&1].maps);
        }
        assert_eq!(
            actual[&1].maps,
            e.evaluate_set(&p, 1, [1024, 513], &|| false).unwrap().maps
        );
    }
    assert_eq!(p.selections[0].triangles, vec![3, 0, 2]);
}

#[test]
fn compiled_unsorted_selection_has_known_membership_and_empty_behavior() {
    let mut p = project();
    p.selections.push(Selection {
        id: 2,
        name: "both".into(),
        mesh_hash: p.mesh.sha256.clone(),
        triangles: vec![1, 0],
    });
    let mut layer = fill(3, 1.);
    layer.mask.selection = Some(2);
    p.texture_sets[0].layers.push(layer);
    let mut e = evaluator();
    let both = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!(both.maps[&Channel::BaseColor].pixel(1, 1)[0] > 0.99);
    assert!(both.maps[&Channel::BaseColor].pixel(30, 14)[0] > 0.99);
    assert_eq!(p.selections[0].triangles, vec![1, 0]);
    p.selections[0].triangles = vec![0];
    let half = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(half.maps[&Channel::BaseColor].pixel(1, 1)[0], 0.5);
    assert!(half.maps[&Channel::BaseColor].pixel(30, 14)[0] > 0.99);
    p.selections[0].triangles.clear();
    let empty = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(empty.maps[&Channel::BaseColor].pixel(30, 14)[0], 0.5);
}
#[test]
fn incremental_all_channels_edge_stroke_moves_match_full() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    p.texture_sets[0].resolution = [517, 259];
    let mut brush = stroke(PaintMode::Paint, 1.);
    brush.reference_resolution = [517, 259];
    brush.brush.radius = 12.;
    brush.brush.angle = 0.7;
    brush.brush.channels = Channel::ALL
        .into_iter()
        .map(|c| {
            (
                c,
                if c == Channel::Normal {
                    [0.3, 0.2, 1., 1.]
                } else {
                    [0.2, 0.2, 0.2, 1.]
                },
            )
        })
        .collect();
    p.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "all channels",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![brush],
        },
    ));
    let mut cache = PreviewCache::default();
    let mut e = evaluator();
    for point in [[0., 0., 1.], [1., 1., 1.], [0.495, 0.99, 1.]] {
        let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[0].operation
        else {
            unreachable!()
        };
        strokes[0].path = StrokePath::Uv {
            points: vec![point],
        };
        let actual = cache
            .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
            .unwrap();
        assert_eq!(
            actual[&1].maps,
            e.evaluate_set(&p, 1, [517, 259], &|| false).unwrap().maps
        );
    }
}

#[test]
fn incremental_cache_reuses_unchanged_texture_sets() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut mesh = (*project().mesh).clone();
    mesh.materials.push("second".into());
    mesh.triangles[1].material = 1;
    let mut p = AssetProject::new(mesh, [32, 16]).unwrap();
    p.texture_sets[0].layers.push(fill(3, 0.2));
    p.texture_sets[1].layers.push(fill(4, 0.8));
    let mut e = evaluator();
    let mut cache = PreviewCache::default();
    let before = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    p.texture_sets[0].layers[0].opacity = 0.3;
    let after = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert_eq!(cache.stats().reused_sets, 1);
    assert!(Arc::ptr_eq(&before[&2], &after[&2]));
    assert_eq!(
        after[&1].maps,
        e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap().maps
    );
}

#[test]
fn enabling_a_color_group_reuses_other_channels_and_restores_exact_pixels() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    let mut group = fill(3, 1.);
    group.operation = MaterialOperation::Group;
    let mut child = fill(4, 0.8);
    child.parent = Some(3);
    p.texture_sets[0].layers = vec![fill(2, 0.1), group, child];
    let mut cache = PreviewCache::default();
    let mut e = evaluator();
    let before = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    p.texture_sets[0].layers[1].enabled = false;
    let hidden = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert!(
        Arc::ptr_eq(
            &before[&1].maps[&Channel::Roughness],
            &hidden[&1].maps[&Channel::Roughness]
        ),
        "a color-only visibility edit must not regenerate seven unrelated channels"
    );
    assert_eq!(cache.stats().reused_channels, 7);
    assert!((hidden[&1].maps[&Channel::BaseColor].pixel(4, 4)[0] - 0.1).abs() < 0.00001);
    p.texture_sets[0].layers[1].enabled = true;
    let restored = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert_eq!(restored[&1].maps, before[&1].maps);
    assert_eq!(
        restored[&1].maps,
        e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap().maps
    );
}

#[test]
fn hiding_height_group_also_invalidates_derived_normals() {
    use std::sync::Arc;
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let mut p = project();
    let mut group = MaterialLayer::new(2, "height group", MaterialOperation::Group);
    group.channels = [(Channel::Height, [0.; 4])].into();
    let mut mark = stroke(PaintMode::Paint, 1.);
    mark.brush.hardness = 0.3;
    mark.brush.channels = [(Channel::Height, [0.05, 0., 0., 1.])].into();
    let mut child = MaterialLayer::new(
        3,
        "raised paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![mark],
        },
    );
    child.parent = Some(2);
    child.channels = group.channels.clone();
    p.texture_sets[0].layers = vec![group, child];
    let mut cache = PreviewCache::default();
    let mut e = evaluator();
    let before = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    p.texture_sets[0].layers[0].enabled = false;
    let hidden = cache
        .evaluate(&mut e, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert_eq!(cache.stats().reused_channels, 6);
    assert!(before[&1].maps[&Channel::Normal] != hidden[&1].maps[&Channel::Normal]);
    assert_eq!(
        hidden[&1].maps,
        e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap().maps
    );
    assert!(
        hidden[&1].maps[&Channel::Normal]
            .data
            .chunks_exact(4)
            .all(|p| p == [0.5, 0.5, 1., 1.])
    );
}
