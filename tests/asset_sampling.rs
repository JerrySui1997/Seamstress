use texture_workshop::asset::{sampling::*, *};

fn project() -> AssetProject {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "sampling",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [128, 64]).unwrap();
    let mut first = MaterialLayer::new(2, "below", MaterialOperation::Fill);
    first
        .channels
        .insert(Channel::BaseColor, [0.1, 0.2, 0.3, 1.]);
    let group = MaterialLayer::new(3, "group", MaterialOperation::Group);
    let mut under = MaterialLayer::new(4, "under in group", MaterialOperation::Fill);
    under.parent = Some(3);
    let mut target = MaterialLayer::new(
        5,
        "target",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    target.parent = Some(3);
    let mut above = MaterialLayer::new(6, "above in group", MaterialOperation::Fill);
    above.parent = Some(3);
    project.texture_sets[0].layers = vec![
        first,
        group,
        under,
        target,
        above,
        MaterialLayer::new(7, "above root", MaterialOperation::Fill),
    ];
    project
}
#[test]
fn sampled_prefix_preserves_group_ancestry_order_and_source() {
    let project = project();
    let before = project.clone();
    let below = prefix_project(&project, 1, 5, false, &|| false).unwrap();
    assert_eq!(
        below.texture_sets[0]
            .layers
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>(),
        vec![2, 3, 4]
    );
    assert_eq!(below.texture_sets[0].layers[2].parent, Some(3));
    below.validate(8).unwrap();
    let current = prefix_project(&project, 1, 5, true, &|| false).unwrap();
    assert_eq!(
        current.texture_sets[0]
            .layers
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>(),
        vec![2, 3, 4, 5]
    );
    assert_eq!(project, before);
    assert!(prefix_project(&project, 1, 5, true, &|| true).is_err());
    assert!(prefix_project(&project, 1, 999, false, &|| false).is_err());
}
#[test]
fn captured_float_resource_preserves_signed_height_precision_and_rejects_bad_inputs() {
    let pixels = texture_workshop::pixels::Pixels {
        width: 2,
        height: 1,
        channels: 4,
        bits: 32,
        data: vec![-0.001234567, 0., 0., 1., 0.003456789, 0., 0., 1.],
    };
    let bytes = encode_map(&pixels, Channel::Height, &|| false).unwrap();
    let (size, channel, decoded) = decode_map(&bytes, 4096, &|| false).unwrap();
    assert_eq!(size, [2, 1]);
    assert_eq!(channel, Channel::Height);
    assert_eq!(decoded.concat(), pixels.data);
    assert!(decode_map(&bytes[..bytes.len() - 1], 4096, &|| false).is_err());
    assert!(decode_map(&bytes, 16, &|| false).is_err());
    assert!(decode_map(&bytes, 4096, &|| true).is_err());
    let mut bad = pixels;
    bad.data[0] = f32::NAN;
    assert!(encode_map(&bad, Channel::Height, &|| false).is_err());
}
#[test]
fn captured_rect_uses_exclusive_bounds_and_lower_left_uvs() {
    let capture = SourceCapture {
        mesh_hash: "a".repeat(64),
        texture_set_id: 1,
        layer_id: 5,
        source_revision: 7,
        resolution: [128, 64],
        rect: [32, 8, 96, 40],
        images: Default::default(),
    };
    assert_eq!(capture.image_uv([0.25, 0.375]).unwrap(), [0., 0.]);
    assert_eq!(capture.image_uv([0.75, 0.875]).unwrap(), [1., 1.]);
    let mut bad = capture;
    bad.rect = [32, 8, 32, 40];
    assert!(bad.image_uv([0.5, 0.5]).is_err());
}

#[test]
fn imported_smudge_knots_reject_extreme_uvs_and_unordered_arcs() {
    let p = project();
    let original = p.clone();
    for knots in [
        vec![[f32::MAX, 0.5, 0., 0.]],
        vec![[0.5, 0.5, 2., 0.]],
        vec![[0.5, 0.5, 0., 0.], [0.6, 0.5, 2., 0.], [0.7, 0.5, 1., 0.]],
    ] {
        let stroke = Stroke {
            protection: None,
            particles: None,
            evaluator_version: 2,
            reference_resolution: [128, 64],
            mode: PaintMode::Smudge,
            brush: Brush::default(),
            path: StrokePath::Uv {
                points: vec![[0.5, 0.5, 1.]],
            },
            clone_offset: [0.; 2],
            projector: None,
            sampling: Some(StrokeSampling {
                knots,
                ..Default::default()
            }),
        };
        let error = p.validate_strokes(&[stroke]).unwrap_err();
        assert!(error.contains("knot") || error.contains("arc"), "{error}");
    }
    assert_eq!(p, original);
}
