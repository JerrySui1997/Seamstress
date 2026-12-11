use std::{collections::BTreeMap, sync::Arc};
use texture_workshop::{pixels::Pixels, reconstruction::*};

#[test]
fn appearance_island_does_not_change_structural_height_or_normals() {
    let source = image(32, 32, 0.4);
    let g = graph(32, 32);
    let mut s = settings();
    s.modifier.smoothing = 0.5;
    s.solve_iterations = 16;
    let a = relief::generate(&source, &g, &s, &[], None, None, &|| false).unwrap();
    let mut patch = g.clone();
    let mut r = patch.regions[0].clone();
    r.id = 2;
    r.role = RegionRole::Appearance;
    patch.regions.push(r);
    let labels = Arc::make_mut(&mut patch.labels);
    for y in 12..20 {
        for x in 12..20 {
            labels[y * 32 + x] = 2;
        }
    }
    patch = valid(&patch);
    let b = relief::generate(&source, &patch, &s, &[], None, None, &|| false).unwrap();
    assert_eq!(a.height, b.height);
    assert_eq!(a.normal, b.normal);
    assert_eq!(a.lines, b.lines);
    assert_eq!(b.graph.labels[16 * 32 + 16], 2);
}

#[test]
fn global_zero_line_weight_suppresses_all_ink() {
    let source = image(16, 8, 0.4);
    let mut g = graph(16, 8);
    g.labels = Arc::new((0..128).map(|i| if i % 16 < 8 { 1 } else { 2 }).collect());
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    g = valid(&g);
    let mut s = settings();
    s.modifier.line_weight = 0.;
    let a = relief::generate(&source, &g, &s, &[], None, None, &|| false).unwrap();
    assert!(a.lines.data.iter().all(|v| *v == 0.));
    assert!(a.ink.data.chunks_exact(4).all(|p| p[3] == 0.));
}

#[test]
fn storing_checks_cancellation_between_map_encodes() {
    let g = graph(8, 8);
    let b = relief::generate(&image(8, 8, 0.3), &g, &settings(), &[], None, None, &|| {
        false
    })
    .unwrap();
    let calls = std::cell::Cell::new(0usize);
    let result = export::store_cancellable(&b, "test", &|| {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    });
    assert!(result.is_err());
    assert_eq!(calls.get(), 3);
}

#[test]
fn global_bevel_controls_geometry_cue_suppression() {
    let mut g = graph(48, 8);
    g.labels = Arc::new((0..384).map(|i| if i % 48 < 24 { 1 } else { 2 }).collect());
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    g = valid(&g);
    let h = scalar(48, 8, |x, _| {
        if x < 24 {
            0.1
        } else {
            0.1 + ((x - 24).min(12) as f32 / 12.) * 0.4
        }
    });
    let line = LineSettings {
        height: 1.,
        normal: 0.,
        convex: 0.,
        concave: 0.,
        width: 1.,
        threshold: 0.1,
        retain_features: true,
        ..Default::default()
    };
    let (a, _, _) = lines::extract_with_modifier(
        &image(48, 8, 0.4),
        Some(&h),
        None,
        &g,
        &line,
        &RegionModifier::default(),
        &|| false,
    )
    .unwrap();
    let mut modifier = RegionModifier::default();
    modifier.bevel = 16.;
    let (b, _, _) = lines::extract_with_modifier(
        &image(48, 8, 0.4),
        Some(&h),
        None,
        &g,
        &line,
        &modifier,
        &|| false,
    )
    .unwrap();
    assert!((32..40).any(|x| a.pixel(x, 4)[0] > 0.));
    assert!((32..40).all(|x| b.pixel(x, 4)[0] == 0.));
}

#[test]
fn repair_rejects_locked_targets_and_unknown_selection() {
    let source = image(8, 8, 0.3);
    let mut g = graph(8, 8);
    g.regions[0].locked = true;
    let old = source.clone();
    let repair = Repair {
        rect: [0, 0, 4, 4],
        offset: [1, 0],
        region: None,
    };
    assert!(repair::apply(&source, &g, &[repair], &|| false).is_err());
    assert_eq!(source, old);
    g.regions[0].locked = false;
    assert!(
        repair::apply(
            &source,
            &g,
            &[Repair {
                rect: [0, 0, 4, 4],
                offset: [1, 0],
                region: Some(999)
            }],
            &|| false
        )
        .is_err()
    );
}

#[test]
fn repair_removes_vanished_region_and_its_constraints() {
    let source = image(16, 8, 0.3);
    let mut g = graph(16, 8);
    g.labels = Arc::new((0..128).map(|i| if i % 16 < 8 { 1 } else { 2 }).collect());
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    g = valid(&g);
    g.overlaps.push(Overlap {
        upper: 1,
        lower: 2,
        rect: [0, 0, 16, 8],
        height: 0.1,
    });
    let (_, out, _) = repair::apply(
        &source,
        &g,
        &[Repair {
            rect: [0, 0, 8, 8],
            offset: [8, 0],
            region: Some(1),
        }],
        &|| false,
    )
    .unwrap();
    graph::validate(&out).unwrap();
    assert_eq!(out.regions.len(), 1);
    assert_eq!(out.regions[0].id, 2);
    assert!(out.overlaps.is_empty());
}

fn image(w: usize, h: usize, v: f32) -> Pixels {
    Pixels::new(w, h, 3, vec![v; w * h * 3]).unwrap()
}
fn graph(w: usize, h: usize) -> PatternGraph {
    PatternGraph {
        width: w,
        height: h,
        family: MaterialFamily::Masonry,
        periodic: false,
        labels: Arc::new(vec![1; w * h]),
        confidence: Arc::new(vec![1.; w * h]),
        regions: vec![Region {
            id: 1,
            name: "piece".into(),
            role: RegionRole::Structural,
            group: None,
            locked: false,
            confidence: 1.,
            modifier: None,
        }],
        groups: vec![],
        adjacency: vec![],
        overlaps: vec![],
        next_id: 2,
        evidence: Default::default(),
    }
}
fn scalar(w: usize, h: usize, f: impl Fn(usize, usize) -> f32) -> Pixels {
    Pixels::new(
        w,
        h,
        1,
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y))
            .collect(),
    )
    .unwrap()
}
fn settings() -> ReconstructionSettings {
    let mut s = ReconstructionSettings::default();
    s.analysis.periodic = false;
    s.modifier.smoothing = 0.;
    s.solve_iterations = 0;
    s
}
fn valid(g: &PatternGraph) -> PatternGraph {
    let mut g = g.clone();
    graph::rebuild(&mut g).unwrap();
    g
}

#[test]
fn analytic_normal_has_correct_axes_and_non_square_metric() {
    let h = scalar(32, 16, |x, y| x as f32 / 32. + y as f32 / 32.);
    let n = relief::normals_from_height(&h, 1., false, &|| false).unwrap();
    let p = n.pixel(10, 8);
    let k = 1. / 3f32.sqrt();
    assert!((p[0] - (0.5 - 0.5 * k)).abs() < 1e-5);
    assert!((p[1] - (0.5 + 0.5 * k)).abs() < 1e-5);
    assert!((p[2] - (0.5 + 0.5 * k)).abs() < 1e-5);
    let flat =
        relief::normals_from_height(&scalar(8, 8, |_, _| 0.4), 0.02, true, &|| false).unwrap();
    assert_eq!(flat.pixel(0, 0), [0.5, 0.5, 1.]);
}
#[test]
fn periodic_normal_seam_uses_wrapped_neighbors() {
    let h = scalar(16, 8, |x, _| (x as f32 * std::f32::consts::TAU / 16.).sin());
    let n = relief::normals_from_height(&h, 0.02, true, &|| false).unwrap();
    assert!(n.pixel(0, 3)[0] < 0.5);
    assert!((n.pixel(0, 3)[1] - 0.5).abs() < 1e-6);
}
#[test]
fn broad_relief_ignores_colour_and_rounds_piece() {
    let g = graph(32, 16);
    let s = settings();
    let a = relief::generate(
        &image(32, 16, 0.1),
        &valid(&g),
        &s,
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    let b = relief::generate(
        &image(32, 16, 0.9),
        &valid(&g),
        &s,
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(a.height, b.height);
    assert!(a.height.pixel(16, 8)[0] > a.height.pixel(0, 8)[0]);
    assert!(a.normal.pixel(8, 8)[0] < 0.5);
    assert!(a.normal.pixel(23, 8)[0] > 0.5);
}
#[test]
fn modifier_precedence_is_local_and_units_are_shared() {
    let mut g = graph(32, 16);
    g.labels = Arc::new((0..512).map(|i| if i % 32 < 16 { 1 } else { 2 }).collect());
    g.regions[0].group = Some(9);
    let mut m = RegionModifier::default();
    m.profile = ShapeProfile::Flat;
    m.elevation = 0.2;
    m.amplitude = 0.;
    g.groups.push(RegionGroup {
        id: 9,
        name: "low".into(),
        modifier: Some(m.clone()),
    });
    let mut r = g.regions[0].clone();
    r.id = 2;
    r.modifier = Some(RegionModifier {
        elevation: 0.7,
        ..m
    });
    g.regions.push(r);
    let a = relief::generate(
        &image(32, 16, 0.5),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    assert!((a.height.pixel(8, 8)[0] - 0.2).abs() < 1e-5);
    assert!((a.height.pixel(24, 8)[0] - 0.7).abs() < 1e-5);
}
#[test]
fn repair_footprint_is_exact_and_carries_labels() {
    let mut g = graph(16, 8);
    g.labels = Arc::new((0..128).map(|i| if i % 16 < 8 { 1 } else { 2 }).collect());
    let src = Pixels::new(16, 8, 1, (0..128).map(|i| i as f32 / 128.).collect()).unwrap();
    let old = src.clone();
    let (out, rg, mask) = repair::apply(
        &src,
        &valid(&g),
        &[Repair {
            rect: [1, 1, 3, 3],
            offset: [8, 0],
            region: Some(1),
        }],
        &|| false,
    )
    .unwrap();
    for y in 0..8 {
        for x in 0..16 {
            let changed = (1..3).contains(&x) && (1..3).contains(&y);
            assert_eq!(mask.pixel(x, y)[0], if changed { 1. } else { 0. });
            assert_eq!(
                out.pixel(x, y),
                src.pixel(if changed { x + 8 } else { x }, y)
            );
            assert_eq!(
                rg.labels[y * 16 + x],
                if changed { 2 } else { g.labels[y * 16 + x] }
            );
        }
    }
    assert_eq!(src, old);
}
#[test]
fn non_periodic_repair_rejects_outside_donor() {
    assert!(
        repair::apply(
            &image(8, 8, 0.2),
            &graph(8, 8),
            &[Repair {
                rect: [0, 0, 2, 2],
                offset: [-1, 0],
                region: None
            }],
            &|| false
        )
        .is_err()
    );
}
#[test]
fn imported_height_drives_matching_normal_and_invalid_maps_fail() {
    let h = scalar(16, 8, |x, _| x as f32 / 16.);
    let mut s = settings();
    s.imported_geometry = true;
    let a = relief::generate(
        &image(16, 8, 0.2),
        &graph(16, 8),
        &s,
        &[],
        Some(&h),
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(a.height.data, h.data);
    assert!(a.normal.pixel(5, 4)[0] < 0.5);
    assert!(
        relief::generate(
            &image(16, 8, 0.2),
            &graph(16, 8),
            &s,
            &[],
            Some(&image(16, 8, 0.2)),
            None,
            &|| false
        )
        .is_err()
    );
    assert!(
        relief::generate(
            &image(16, 8, 0.2),
            &graph(16, 8),
            &s,
            &[],
            None,
            Some(&image(8, 8, 0.2)),
            &|| false
        )
        .is_err()
    );
}
#[test]
fn absent_cues_do_not_invent_lines_or_retain_planes() {
    let mut s = LineSettings::default();
    s.boundaries = 0.;
    s.painted = 0.;
    let (l, ink, m) =
        lines::extract(&image(16, 8, 0.2), None, None, &graph(16, 8), &s, &|| false).unwrap();
    assert!(l.data.iter().all(|v| *v == 0.));
    assert!(ink.data.chunks_exact(4).all(|p| p[3] == 0.));
    assert!(m.is_empty());
}
#[test]
fn appearance_boundaries_are_not_structural_joints() {
    let mut g = graph(16, 8);
    g.labels = Arc::new((0..128).map(|i| if i % 16 < 8 { 1 } else { 2 }).collect());
    g.regions[0].role = RegionRole::Appearance;
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    let (l, _, _) = lines::extract(
        &image(16, 8, 0.2),
        None,
        None,
        &valid(&g),
        &LineSettings::default(),
        &|| false,
    )
    .unwrap();
    assert!(l.data.iter().all(|v| *v == 0.));
}
#[test]
fn height_and_normal_are_independent_line_cues() {
    let mut s = LineSettings::default();
    s.boundaries = 0.;
    s.height = 0.;
    s.normal = 1.;
    s.convex = 0.;
    s.concave = 0.;
    s.threshold = 0.05;
    let n = Pixels::new(
        16,
        8,
        3,
        (0..128)
            .flat_map(|i| {
                if i % 16 < 8 {
                    [0.5, 0.5, 1.]
                } else {
                    [1., 0.5, 0.5]
                }
            })
            .collect(),
    )
    .unwrap();
    let (l, _, _) = lines::extract(
        &image(16, 8, 0.2),
        None,
        Some(&n),
        &graph(16, 8),
        &s,
        &|| false,
    )
    .unwrap();
    assert!(l.data.iter().any(|v| *v > 0.));
}
#[test]
fn rejects_malformed_settings_and_cancels() {
    let src = image(8, 8, 0.2);
    let g = graph(8, 8);
    let mut s = settings();
    s.modifier.amplitude = f32::NAN;
    assert!(relief::generate(&src, &valid(&g), &s, &[], None, None, &|| false).is_err());
    assert!(relief::normals_from_height(&scalar(8, 8, |_, _| 0.), 1., false, &|| true).is_err());
    assert!(
        lines::extract(
            &src,
            None,
            None,
            &valid(&g),
            &LineSettings::default(),
            &|| true
        )
        .is_err()
    );
}
fn branch(g: PatternGraph) -> ReconstructionBranch {
    ReconstructionBranch {
        enabled: true,
        input_hash: "test".into(),
        stack_hash: "stack".into(),
        input: Arc::new(texture_workshop::document::SourceAsset {
            name: "test".into(),
            original_path: None,
            encoded_base64: String::new(),
            sha256: String::new(),
        }),
        graph: Arc::new(g),
        settings: settings(),
        repairs: vec![],
        bundle: None,
    }
}
#[test]
fn export_is_16bit_transactional_and_preserves_ids() {
    let g = graph(16, 8);
    let mut b = relief::generate(
        &image(16, 8, 0.2),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    b.height = Arc::new(scalar(16, 8, |x, _| 0.1 + x as f32 / 200.));
    let root = std::env::temp_dir().join(format!("seamstress-export-{}", std::process::id()));
    let out = root.join("bundle");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir(&root).unwrap();
    export::export_bundle(&out, &branch(g), &b, true, 1, &|| false).unwrap();
    let h = Pixels::decode(&std::fs::read(out.join("height.png")).unwrap()).unwrap();
    assert_eq!(h.bits, 16);
    assert!((h.pixel(1, 1)[0] - 0.1).abs() < 1. / 65535.);
    assert_eq!(
        std::fs::read(out.join("labels.bin")).unwrap().len(),
        18 * 10 * 4
    );
    assert!(out.join("metadata.json").exists());
    assert!(export::export_bundle(&out, &branch(graph(16, 8)), &b, false, 0, &|| false).is_err());
    let cancelled = root.join("cancelled");
    assert!(
        export::export_bundle(&cancelled, &branch(graph(16, 8)), &b, false, 0, &|| true).is_err()
    );
    assert!(!cancelled.exists());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn store_does_not_silently_clip_height() {
    let g = graph(8, 8);
    let mut b = relief::generate(
        &image(8, 8, 0.2),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    b.height = Arc::new(scalar(8, 8, |_, _| 2.));
    assert!(export::store(&b, "test").is_err());
    let _unused: BTreeMap<String, Arc<Pixels>> = BTreeMap::new();
}
#[test]
fn overlap_enforces_crossing_order() {
    let mut g = graph(16, 8);
    g.family = MaterialFamily::Weave;
    g.labels = Arc::new((0..128).map(|i| if i % 16 < 8 { 1 } else { 2 }).collect());
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    g.overlaps.push(Overlap {
        upper: 1,
        lower: 2,
        rect: [0, 0, 16, 8],
        height: 0.15,
    });
    let a = relief::generate(
        &image(16, 8, 0.5),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    let lower = (0..8)
        .flat_map(|y| (8..16).map(move |x| y * 16 + x))
        .map(|i| a.height.data[i])
        .fold(0., f32::max);
    assert!(a.height.pixel(2, 4)[0] >= lower + 0.149);
}
#[test]
fn normal_only_imports_affect_lines_without_inventing_height() {
    let g = graph(16, 8);
    let src = image(16, 8, 0.2);
    let mut s = settings();
    s.imported_geometry = true;
    s.lines.boundaries = 0.;
    s.lines.normal = 1.;
    s.lines.threshold = 0.05;
    let n = Pixels::new(
        16,
        8,
        3,
        (0..128)
            .flat_map(|i| {
                if i % 16 < 8 {
                    [0.5, 0.5, 1.]
                } else {
                    [1., 0.5, 0.5]
                }
            })
            .collect(),
    )
    .unwrap();
    let a = relief::generate(&src, &valid(&g), &s, &[], None, Some(&n), &|| false).unwrap();
    assert!(a.lines.data.iter().any(|v| *v > 0.));
    s.imported_geometry = false;
    let b = relief::generate(&src, &valid(&g), &s, &[], None, None, &|| false).unwrap();
    assert_eq!(a.height, b.height);
    assert_eq!(a.normal, b.normal);
    assert!(
        a.metrics
            .notes
            .iter()
            .any(|v| v.contains("imported normals"))
    );
}
#[test]
fn export_flips_only_normal_green() {
    let g = graph(8, 8);
    let mut b = relief::generate(
        &image(8, 8, 0.2),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    b.normal = Arc::new(Pixels::new(8, 8, 3, [0.2, 0.3, 0.9].repeat(64)).unwrap());
    let root = std::env::temp_dir().join(format!("seamstress-flip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    export::export_bundle(&root, &branch(g), &b, true, 0, &|| false).unwrap();
    let n = Pixels::decode(&std::fs::read(root.join("normal.png")).unwrap()).unwrap();
    assert!((n.pixel(0, 0)[0] - 0.2).abs() < 1. / 255.);
    assert!((n.pixel(0, 0)[1] - 0.7).abs() < 1. / 255.);
    assert!((n.pixel(0, 0)[2] - 0.9).abs() < 1. / 255.);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn structural_joint_suppresses_duplicate_bevel_outlines() {
    let mut g = graph(32, 8);
    g.labels = Arc::new((0..256).map(|i| if i % 32 < 16 { 1 } else { 2 }).collect());
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    let h = scalar(32, 8, |x, _| {
        if x < 16 {
            0.5 - ((x as f32 - 12.).max(0.) / 4.) * 0.4
        } else {
            0.1 + ((x as f32 - 16.).min(4.) / 4.) * 0.4
        }
    });
    let mut s = LineSettings::default();
    s.normal = 0.;
    s.convex = 0.;
    s.concave = 0.;
    s.width = 1.;
    s.height = 1.;
    s.threshold = 0.05;
    let (a, _, _) = lines::extract(&image(32, 8, 0.5), Some(&h), None, &valid(&g), &s, &|| {
        false
    })
    .unwrap();
    s.height = 0.;
    let (b, _, _) = lines::extract(&image(32, 8, 0.5), Some(&h), None, &valid(&g), &s, &|| {
        false
    })
    .unwrap();
    for x in 10..22 {
        assert_eq!(a.pixel(x, 4), b.pixel(x, 4), "double bevel at {x}");
    }
}
#[test]
fn periodic_piece_fit_uses_short_wrapped_extent() {
    let mut g = graph(32, 16);
    g.periodic = true;
    g.regions[0].modifier = Some(RegionModifier {
        bevel: 0.,
        ..Default::default()
    });
    g.labels = Arc::new(
        (0..512)
            .map(|i| if i % 32 < 5 || i % 32 >= 27 { 1 } else { 2 })
            .collect(),
    );
    let mut r = g.regions[0].clone();
    r.id = 2;
    r.modifier = Some(RegionModifier {
        profile: ShapeProfile::Flat,
        ..Default::default()
    });
    g.regions.push(r);
    let a = relief::generate(
        &image(32, 16, 0.2),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    assert!(a.height.pixel(0, 8)[0] > a.height.pixel(4, 8)[0] + 0.02);
    assert!((a.height.pixel(0, 8)[0] - a.height.pixel(31, 8)[0]).abs() < 0.02);
}
#[test]
fn smoothing_one_piece_does_not_change_other_piece() {
    let mut g = graph(32, 16);
    g.labels = Arc::new((0..512).map(|i| if i % 32 < 16 { 1 } else { 2 }).collect());
    g.regions[0].modifier = Some(RegionModifier {
        smoothing: 0.,
        ..Default::default()
    });
    let mut r = g.regions[0].clone();
    r.id = 2;
    g.regions.push(r);
    let mut s = settings();
    s.solve_iterations = 24;
    let a = relief::generate(
        &image(32, 16, 0.2),
        &valid(&g),
        &s,
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    g.regions[1].modifier.as_mut().unwrap().smoothing = 1.;
    let b = relief::generate(
        &image(32, 16, 0.2),
        &valid(&g),
        &s,
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    for y in 0..16 {
        for x in 0..16 {
            assert!((a.height.pixel(x, y)[0] - b.height.pixel(x, y)[0]).abs() < 1e-6);
        }
    }
}
#[test]
fn cancellation_after_staging_removes_only_stage() {
    let g = graph(8, 8);
    let b = relief::generate(
        &image(8, 8, 0.2),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    let root = std::env::temp_dir().join(format!("seamstress-cancel-stage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("preserve.txt"), b"keep").unwrap();
    let calls = std::cell::Cell::new(0usize);
    assert!(
        export::export_bundle(&root.join("result"), &branch(g), &b, false, 0, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 5
        })
        .is_err()
    );
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    assert_eq!(std::fs::read(root.join("preserve.txt")).unwrap(), b"keep");
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn hysteresis_keeps_weak_connected_stroke_and_rejects_isolated_noise() {
    let g = graph(32, 24);
    let h = scalar(32, 24, |x, y| {
        let strength = if y < 8 { 0.08 } else { 0.015 };
        if x >= 8 && x < 16 {
            strength
        } else if (22..26).contains(&x) && (16..20).contains(&y) {
            0.015
        } else {
            0.
        }
    });
    let s = LineSettings {
        boundaries: 0.,
        height: 1.,
        normal: 0.,
        convex: 0.,
        concave: 0.,
        painted: 0.,
        threshold: 0.2,
        width: 1.,
        ..Default::default()
    };
    let (l, _, _) = lines::extract(&image(32, 24, 0.5), Some(&h), None, &g, &s, &|| false).unwrap();
    assert!(l.pixel(8, 15)[0] > 0., "connected weak edge should survive");
    assert_eq!(
        l.pixel(22, 18)[0],
        0.,
        "isolated weak edge should be discarded"
    );
}
#[test]
fn coarse_geometry_cue_survives_single_pixel_detail_noise() {
    let g = graph(32, 16);
    let h = scalar(32, 16, |x, y| {
        let z = if x < 16 { 0.2 } else { 0.6 };
        z + if (x + y) % 2 == 0 { 0.03 } else { -0.03 }
    });
    let s = LineSettings {
        boundaries: 0.,
        height: 1.,
        normal: 0.,
        convex: 0.,
        concave: 0.,
        painted: 0.,
        threshold: 0.25,
        width: 1.,
        detail: 0.,
        ..Default::default()
    };
    let (l, _, _) = lines::extract(&image(32, 16, 0.5), Some(&h), None, &g, &s, &|| false).unwrap();
    assert!(l.pixel(16, 8)[0] > 0.5);
    assert_eq!(l.pixel(4, 8)[0], 0.);
}
#[test]
fn generation_rejects_dangling_graph_references() {
    let src = image(8, 8, 0.2);
    let mut g = graph(8, 8);
    g.regions[0].group = Some(77);
    assert!(relief::generate(&src, &g, &settings(), &[], None, None, &|| false).is_err());
}
#[test]
fn imported_geometry_uses_the_same_repair_footprint() {
    let g = graph(16, 8);
    let mut s = settings();
    s.imported_geometry = true;
    let h = scalar(16, 8, |x, _| x as f32 / 16.);
    let repair = Repair {
        rect: [1, 1, 3, 3],
        offset: [8, 0],
        region: None,
    };
    let b = relief::generate(
        &image(16, 8, 0.2),
        &g,
        &s,
        &[repair],
        Some(&h),
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(b.height.pixel(1, 1)[0], 9. / 16.);
    assert_eq!(b.height.pixel(0, 1)[0], 0.);
    assert_eq!(b.height.pixel(3, 1)[0], 3. / 16.);
}
#[test]
fn imported_normal_feature_is_retained_for_exact_export() {
    let g = graph(16, 8);
    let mut s = settings();
    s.imported_geometry = true;
    s.lines.boundaries = 0.;
    s.lines.normal = 1.;
    s.lines.height = 0.;
    s.lines.convex = 0.;
    s.lines.concave = 0.;
    let n = Pixels::new(
        16,
        8,
        3,
        (0..128)
            .flat_map(|i| {
                if i % 16 < 8 {
                    [0.5, 0.5, 1.]
                } else {
                    [1., 0.5, 0.5]
                }
            })
            .collect(),
    )
    .unwrap();
    let b = relief::generate(&image(16, 8, 0.2), &g, &s, &[], None, Some(&n), &|| false).unwrap();
    assert_eq!(b.feature_masks.len(), 1);
    assert!(b.feature_masks["normal"].data.iter().any(|v| *v > 0.));
}
#[test]
fn overlap_constraints_are_order_independent() {
    let mut g = graph(24, 8);
    g.labels = Arc::new((0..192).map(|i| 1 + (i % 24 / 8) as u32).collect());
    for id in 2..=3 {
        let mut r = g.regions[0].clone();
        r.id = id;
        g.regions.push(r);
    }
    g.overlaps = vec![
        Overlap {
            upper: 1,
            lower: 2,
            rect: [0, 0, 24, 8],
            height: 0.1,
        },
        Overlap {
            upper: 2,
            lower: 3,
            rect: [0, 0, 24, 8],
            height: 0.1,
        },
    ];
    let a = relief::generate(
        &image(24, 8, 0.5),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    g.overlaps.reverse();
    let b = relief::generate(
        &image(24, 8, 0.5),
        &valid(&g),
        &settings(),
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(a.height, b.height);
    assert!(a.height.pixel(4, 4)[0] >= a.height.pixel(12, 4)[0] + 0.099);
}
