use super::*;
use crate::asset::stabilization::control::{Counters, ScratchBudget, WorkControl};
use crate::asset::{evaluator::GpuEvaluator, *};
use crate::gpu::GpuContext;
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};

fn gpu() -> GpuContext {
    static GPU: OnceLock<GpuContext> = OnceLock::new();
    GPU.get_or_init(|| GpuContext::headless().unwrap()).clone()
}
fn fixture() -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "sampled quad").unwrap();
    let mut p = AssetProject::new(mesh, [64, 32]).unwrap();
    let mut images = BTreeMap::new();
    for channel in [
        Channel::BaseColor,
        Channel::Roughness,
        Channel::Normal,
        Channel::Height,
    ] {
        let mut data = Vec::new();
        for _y in 0..32 {
            for x in 0..64 {
                let v = f32::from(x >= 32);
                data.extend(match channel {
                    Channel::Normal => [0.8, 0.5, 0.9, 1.],
                    Channel::Height => {
                        [if x >= 32 { 0.003456789 } else { -0.001234567 }, 0., 0., 1.]
                    }
                    _ => [v, v, v, 1.],
                });
            }
        }
        let pixels = Pixels {
            width: 64,
            height: 32,
            channels: 4,
            bits: 32,
            data,
        };
        let bytes = encode_map(&pixels, channel, &|| false).unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        p.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: channel.key().into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        images.insert(channel, key);
    }
    let mut source = MaterialLayer::new(
        2,
        "source",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images,
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    source.channels = [
        Channel::BaseColor,
        Channel::Roughness,
        Channel::Normal,
        Channel::Height,
    ]
    .into_iter()
    .map(|c| (c, [1.; 4]))
    .collect();
    let mut paint = MaterialLayer::new(
        3,
        "sampling",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.channels = source.channels.clone();
    p.texture_sets[0].layers = vec![source, paint];
    p
}
fn stroke(mode: PaintMode, points: Vec<[f32; 3]>) -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        mode,
        evaluator_version: 2,
        reference_resolution: [64, 32],
        projector: None,
        sampling: Some(StrokeSampling::default()),
        brush: Brush {
            radius: 12.,
            hardness: 1.,
            flow: 1.,
            opacity: 1.,
            channels: [(Channel::Roughness, [1.; 4])].into(),
            ..Default::default()
        },
        clone_offset: [0.; 2],
        path: StrokePath::Uv { points },
    }
}
fn capture(p: &mut AssetProject, s: &mut Stroke) {
    let mut control = WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default()));
    let resources = prepare(p, 1, 3, 7, s, &gpu(), &|| false, &mut control).unwrap();
    p.resources.extend(resources);
    p.validate_strokes(std::slice::from_ref(s)).unwrap();
}
fn append(p: &mut AssetProject, s: Stroke) {
    let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[1].operation
    else {
        panic!()
    };
    strokes.push(s);
}
fn render(p: &AssetProject) -> evaluator::EvaluatedSet {
    GpuEvaluator::new(gpu())
        .unwrap()
        .evaluate_set(p, 1, [64, 32], &|| false)
        .unwrap()
}

#[test]
fn sampling_capture_window_is_exact_selected_and_does_not_bake_height_into_normals() {
    let p = fixture();
    let mut evaluator = GpuEvaluator::new(gpu()).unwrap();
    let maps = evaluator
        .evaluate_source_window(
            &p,
            1,
            [64, 32],
            [30, 7, 35, 11],
            &[Channel::Normal, Channel::Height],
            &|| false,
        )
        .unwrap();
    assert_eq!(maps.resolution, [5, 4]);
    assert_eq!(maps.maps.len(), 2);
    for p in maps.maps[&Channel::Normal].data.as_chunks::<4>().0 {
        for (value, expected) in p.iter().zip([0.8, 0.5, 0.9, 1.]) {
            assert!((value - expected).abs() < 1e-6);
        }
    }
    assert_eq!(maps.maps[&Channel::Height].pixel(0, 0)[0], -0.001234567);
    assert_eq!(maps.maps[&Channel::Height].pixel(4, 3)[0], 0.003456789);
    assert!(
        evaluator
            .evaluate_source_window(
                &p,
                1,
                [64, 32],
                [30, 7, 35, 11],
                &[Channel::Normal],
                &|| true
            )
            .is_err()
    );
    let full = evaluator.evaluate_set(&p, 1, [64, 32], &|| false).unwrap();
    assert_eq!(full.resolution, [64, 32]);
    assert_eq!(full.maps.len(), 8);
    assert_ne!(
        full.maps[&Channel::Normal].pixel(31, 8),
        maps.maps[&Channel::Normal].pixel(0, 0)
    );
}

#[test]
fn sampling_blur_uses_linear_colour_reference_texels_and_preserves_signed_height() {
    let mut p = fixture();
    let mut s = stroke(PaintMode::Blur, vec![[0.5, 0.5, 1.]]);
    s.brush.channels = [Channel::BaseColor, Channel::Roughness, Channel::Height]
        .into_iter()
        .map(|c| (c, [0.; 4]))
        .collect();
    s.sampling.as_mut().unwrap().settings.blur_radius_texels = 4.;
    capture(&mut p, &mut s);
    let c = s.sampling.as_ref().unwrap().capture.as_ref().unwrap();
    assert!(c.rect[2] - c.rect[0] < 64);
    assert_eq!(c.resolution, [64, 32]);
    append(&mut p, s);
    let maps = render(&p);
    // Left edge texel: weights .25 black + .5 black + .25 white.
    assert!((maps.maps[&Channel::Roughness].pixel(31, 16)[0] - 0.25).abs() < 1e-5);
    assert!((maps.maps[&Channel::BaseColor].pixel(31, 16)[0] - 0.5370987).abs() < 1e-5);
    let height = -0.001234567 * 0.75 + 0.003456789 * 0.25;
    assert!((maps.maps[&Channel::Height].pixel(31, 16)[0] - height).abs() < 1e-8);
    assert_eq!(maps.maps[&Channel::Roughness].pixel(0, 0)[0], 0.);
}

#[test]
fn sampling_window_keeps_dimensions_and_raw_normals_without_double_relief() {
    let p = fixture();
    let mut e = GpuEvaluator::new(gpu()).unwrap();
    let maps = e
        .evaluate_source_window(
            &p,
            1,
            [64, 32],
            [24, 8, 40, 24],
            &[Channel::Normal, Channel::Height],
            &|| false,
        )
        .unwrap();
    assert_eq!(maps.resolution, [16, 16]);
    assert_eq!(maps.maps.len(), 2);
    for pixel in maps.maps[&Channel::Normal].data.as_chunks::<4>().0 {
        for (a, b) in pixel.iter().zip([0.8, 0.5, 0.9, 1.]) {
            assert!((a - b).abs() < 1e-6);
        }
    }
    assert_eq!(maps.maps[&Channel::Height].pixel(0, 0)[0], -0.001234567);
    // Capturing must restore normal full-evaluation behavior even after rejection.
    assert!(
        e.evaluate_source_window(&p, 1, [64, 32], [0, 0, 0, 1], &[Channel::Normal], &|| false)
            .is_err()
    );
    let full = e.evaluate_set(&p, 1, [64, 32], &|| false).unwrap();
    assert_eq!(full.resolution, [64, 32]);
    assert!(
        full.maps[&Channel::Normal].pixel(31, 16)[0] != maps.maps[&Channel::Normal].pixel(7, 8)[0]
    );
}

#[test]
fn sampling_cached_and_resident_replay_match_full_maps() {
    use crate::asset::evaluator::{incremental::PreviewCache, resident::ResidentReadback};
    let mut p = fixture();
    let mut s = stroke(PaintMode::Blur, vec![[0.5, 0.5, 1.]]);
    s.brush.channels.insert(Channel::Height, [0., 0., 0., 1.]);
    s.brush.channels.insert(Channel::Normal, [0., 0., 1., 1.]);
    capture(&mut p, &mut s);
    append(&mut p, s);
    let context = gpu();
    let mut e = GpuEvaluator::new(context.clone()).unwrap();
    let mut cache = PreviewCache::default();
    let p = Arc::new(p);
    for iteration in 0..2 {
        let cached = cache.evaluate(&mut e, p.clone(), 64, &|| false).unwrap();
        let full = render(&p);
        let snapshot = Arc::new(
            e.evaluate_resident(&p, iteration, iteration, &|| false)
                .unwrap(),
        );
        let observed = ResidentReadback::new(context.clone())
            .request(snapshot, 1, &Channel::ALL, [0, 0, 64, 32])
            .unwrap()
            .wait(std::time::Duration::from_secs(30))
            .unwrap();
        for channel in Channel::ALL {
            assert_eq!(cached[&1].maps[&channel].data, full.maps[&channel].data);
            assert_eq!(observed.maps[&channel].data, full.maps[&channel].data);
        }
    }
    assert_eq!(cache.stats().reused_sets, 1);
    assert!(e.layer_cache_stats().hits > 0);
}

#[test]
fn sampling_clone_below_excludes_target_and_retains_source_after_edit_and_archive() {
    let mut p = fixture();
    let mut earlier = stroke(PaintMode::Paint, vec![[0.2, 0.5, 1.]]);
    earlier.sampling = None;
    earlier.brush.channels = [(Channel::Roughness, [0.7, 0.7, 0.7, 1.])].into();
    append(&mut p, earlier);
    let mut s = stroke(PaintMode::CloneBelow, vec![[0.7, 0.5, 1.]]);
    s.clone_offset = [-0.5, 0.];
    capture(&mut p, &mut s);
    let captured = s.sampling.as_ref().unwrap().capture.as_ref().unwrap();
    assert_eq!(captured.source_revision, 7);
    let resources = prepare(
        &p,
        1,
        3,
        99,
        &mut s.clone(),
        &gpu(),
        &|| false,
        &mut WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default())),
    )
    .unwrap();
    assert!(resources.is_empty());
    append(&mut p, s);
    let before = render(&p);
    assert_eq!(before.maps[&Channel::Roughness].pixel(44, 16)[0], 0.);
    // Change source to white; the committed clone stays black.
    p.texture_sets[0].layers[0].operation = MaterialOperation::Fill;
    p.texture_sets[0].layers[0]
        .channels
        .insert(Channel::Roughness, [1.; 4]);
    let after = render(&p);
    assert_eq!(after.maps[&Channel::Roughness].pixel(44, 16)[0], 0.);
    assert_eq!(after.maps[&Channel::Roughness].pixel(63, 0)[0], 1.);
    let mut doc = crate::document::Document::default();
    doc.set_asset(p).unwrap();
    let bytes = archive::encode(&doc).unwrap();
    let reopened = archive::decode(&bytes).unwrap();
    let replay = render(reopened.asset.as_ref().unwrap());
    for c in Channel::ALL {
        assert_eq!(after.maps[&c].data, replay.maps[&c].data);
    }
}

#[test]
fn sampling_smudge_direction_density_zero_pull_and_local_blur_replay() {
    let mut p = fixture();
    let mut s = stroke(PaintMode::Smudge, vec![[0.25, 0.5, 1.], [0.75, 0.5, 1.]]);
    s.sampling.as_mut().unwrap().settings.smudge_pull = 1.;
    capture(&mut p, &mut s);
    let mut dense = s.clone();
    dense.sampling = Some(StrokeSampling {
        settings: s.sampling.as_ref().unwrap().settings.clone(),
        ..Default::default()
    });
    dense.path = StrokePath::Uv {
        points: (0..=32).map(|i| [0.25 + i as f32 / 64., 0.5, 1.]).collect(),
    };
    capture(&mut p, &mut dense);
    assert_eq!(
        s.sampling.as_ref().unwrap().knots,
        dense.sampling.as_ref().unwrap().knots
    );
    let mut q = p.clone();
    append(&mut p, s);
    append(&mut q, dense);
    let a = render(&p);
    let b = render(&q);
    assert_eq!(
        a.maps[&Channel::Roughness].data,
        b.maps[&Channel::Roughness].data
    );
    assert_eq!(a.maps[&Channel::Roughness].pixel(40, 16)[0], 0.);
    let mut zero = stroke(PaintMode::Smudge, vec![[0.25, 0.5, 1.], [0.75, 0.5, 1.]]);
    zero.sampling.as_mut().unwrap().settings.smudge_pull = 0.;
    let mut r = fixture();
    r.texture_sets[0].layers[1].opacity = 0.3;
    let original = render(&r);
    capture(&mut r, &mut zero);
    append(&mut r, zero);
    assert_eq!(
        original.maps[&Channel::Roughness].data,
        render(&r).maps[&Channel::Roughness].data
    );
    // Blur samples earlier target content, as opposed to Clone below.
    let mut blur = stroke(PaintMode::Blur, vec![[0.625, 0.5, 1.]]);
    capture(&mut p, &mut blur);
    let c = blur.sampling.unwrap().capture.unwrap();
    let (_, _, pixels) = decode_map(
        &p.resources[&c.images[&Channel::Roughness]].bytes,
        MAX_SOURCE_BYTES,
        &|| false,
    )
    .unwrap();
    let x = 40 - c.rect[0];
    let y = 16 - c.rect[1];
    assert!(pixels[(y * (c.rect[2] - c.rect[0]) + x) as usize][0] < 0.01);
}

#[test]
fn sampling_preparation_rejects_budget_polygon_and_cancel_without_mutation() {
    let p = fixture();
    let before = p.clone();
    let mut s = stroke(PaintMode::Smudge, vec![[0.5, 0.5, 1.]]);
    let mut control = WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default()));
    assert!(prepare(&p, 1, 3, 0, &mut s, &gpu(), &|| true, &mut control).is_err());
    s.path = StrokePath::UvPolygon {
        points: vec![[0., 0.], [1., 0.], [1., 1.]],
    };
    assert!(
        prepare(&p, 1, 3, 0, &mut s, &gpu(), &|| false, &mut control)
            .unwrap_err()
            .contains("brush path")
    );
    let mut large = p.clone();
    large.texture_sets[0].resolution = [8192, 4096];
    s = stroke(PaintMode::Blur, vec![[0.5, 0.5, 1.]]);
    s.brush.radius = 64.;
    assert!(
        prepare(&large, 1, 3, 0, &mut s, &gpu(), &|| false, &mut control)
            .unwrap_err()
            .contains("32 MiB")
    );
    assert_eq!(p, before);
}

#[test]
fn sampling_surface_bounds_clip_large_triangles_and_knots_restart_at_seams() {
    let p = fixture();
    let mut s = stroke(PaintMode::CloneBelow, vec![]);
    s.path = StrokePath::Surface {
        mesh_hash: p.mesh.sha256.clone(),
        radius_world: 0.01,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0.25, 0.25, 0.5],
            pressure: 1.,
        }],
    };
    let rect = super::geometry::source_rect(&p, 1, &s, &SamplingSettings::default(), &|| false)
        .unwrap()
        .unwrap();
    assert!(rect[2] - rect[0] < 16 && rect[3] - rect[1] < 12, "{rect:?}");
    let mut split = p.clone();
    let mesh = Arc::make_mut(&mut split.mesh);
    // Break UV adjacency of the second triangle without changing positions.
    let mut triangle = mesh.triangles[1].clone();
    for index in &mut triangle.vertices {
        let mut v = mesh.vertices[*index as usize].clone();
        v.uv[0] = v.uv[0] * 0.8 + 0.1;
        *index = mesh.vertices.len() as u32;
        mesh.vertices.push(v);
    }
    mesh.triangles[1] = triangle;
    s.mode = PaintMode::Smudge;
    s.path = StrokePath::Surface {
        mesh_hash: mesh.sha256.clone(),
        radius_world: 0.01,
        points: vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [0.2, 0.3, 0.5],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 1,
                barycentric: [0.2, 0.3, 0.5],
                pressure: 1.,
            },
        ],
    };
    let knots = smudge_knots(&split, &s, &|| false).unwrap();
    assert_eq!(knots.len(), 2);
    assert_eq!(knots[0][2..], [0., 0.]);
    assert_eq!(knots[1][2..], [0., 1.]);
}
