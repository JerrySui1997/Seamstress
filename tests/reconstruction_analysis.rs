use serde_json::json;
use std::sync::Arc;
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{analysis, graph, *},
};

fn separator(w: usize, h: usize) -> Pixels {
    let mut data = Vec::with_capacity(w * h * 3);
    for _y in 0..h {
        for x in 0..w {
            let v = if x < w / 2 { 0.15 } else { 0.85 };
            data.extend_from_slice(&[v, v, v]);
        }
    }
    Pixels::new(w, h, 3, data).unwrap()
}
fn seeded() -> PatternGraph {
    analysis::analyze(
        &separator(48, 32),
        &AnalysisSettings {
            periodic: false,
            seeds: vec![
                Seed { x: 8, y: 16, id: 7 },
                Seed {
                    x: 40,
                    y: 16,
                    id: 19,
                },
            ],
            min_region_area: 1,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap()
}

#[test]
fn markers_follow_an_observed_separator_and_preserve_source() {
    let p = separator(48, 32);
    let original = p.clone();
    let g = analysis::analyze(
        &p,
        &AnalysisSettings {
            periodic: false,
            seeds: vec![
                Seed { x: 8, y: 16, id: 7 },
                Seed {
                    x: 40,
                    y: 16,
                    id: 19,
                },
            ],
            min_region_area: 1,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    for y in 2..30 {
        assert_eq!(g.labels[y * 48 + 23], 7);
        assert_eq!(g.labels[y * 48 + 24], 19);
    }
    assert_eq!(g.regions.len(), 2);
    assert!(g.adjacency.contains(&[7, 19]));
    assert_eq!(p, original);
    graph::validate(&g).unwrap();
}
#[test]
fn equal_opposite_edge_colours_do_not_merge_pieces() {
    let mut p = Pixels::new(40, 24, 3, vec![0.8; 40 * 24 * 3]).unwrap();
    for y in 0..24 {
        for x in 12..28 {
            for c in 0..3 {
                p.data[(y * 40 + x) * 3 + c] = 0.1;
            }
        }
    }
    let g = analysis::analyze(
        &p,
        &AnalysisSettings {
            periodic: true,
            min_region_area: 8,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert_ne!(g.labels[12 * 40 + 3], g.labels[12 * 40 + 36]);
    assert_ne!(g.labels[12 * 40 + 3], g.labels[12 * 40 + 20]);
    assert!(g.adjacency.contains(&[
        g.labels[12 * 40 + 3].min(g.labels[12 * 40 + 36]),
        g.labels[12 * 40 + 3].max(g.labels[12 * 40 + 36])
    ]));
}

#[test]
fn continuous_colour_islands_do_not_invent_elevated_pieces() {
    let p = separator(40, 24);
    let g = analysis::analyze(
        &p,
        &AnalysisSettings {
            family: MaterialFamily::Continuous,
            periodic: false,
            min_region_area: 1,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(g.regions.len(), 1);
    let g = analysis::analyze(
        &p,
        &AnalysisSettings {
            periodic: false,
            min_region_area: 1,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(g.family, MaterialFamily::Continuous);
    assert_eq!(
        g.regions
            .iter()
            .filter(|r| r.role == RegionRole::Structural)
            .count(),
        1
    );
    assert!(g.regions.iter().any(|r| r.role == RegionRole::Appearance));
}
#[test]
fn cancellation_is_polled_during_analysis() {
    let polls = std::cell::Cell::new(0);
    let error = analysis::analyze(&separator(128, 128), &AnalysisSettings::default(), &|| {
        polls.set(polls.get() + 1);
        polls.get() > 8
    })
    .unwrap_err();
    assert!(error.contains("cancel"));
    assert!(polls.get() > 8);
}
#[test]
fn deterministic_cancelled_and_periodic_identity() {
    let a = seeded();
    assert_eq!(a, seeded());
    assert!(
        analysis::analyze(&separator(32, 32), &Default::default(), &|| true)
            .unwrap_err()
            .contains("cancel")
    );
    let mut s = AnalysisSettings {
        periodic: true,
        seeds: vec![
            Seed { x: 1, y: 8, id: 11 },
            Seed {
                x: 30,
                y: 8,
                id: 12,
            },
        ],
        ..Default::default()
    };
    let p = Pixels::new(32, 16, 3, vec![0.5; 32 * 16 * 3]).unwrap();
    let g = analysis::analyze(&p, &s, &|| false).unwrap();
    assert_eq!(g.labels[8 * 32 + 1], 11);
    assert_eq!(g.labels[8 * 32 + 30], 12);
    s.family = MaterialFamily::Continuous;
    s.seeds.clear();
    let g = analysis::analyze(&p, &s, &|| false).unwrap();
    assert_eq!(g.regions.len(), 1);
    assert_eq!(g.regions[0].role, RegionRole::Structural);
    assert!(g.regions[0].modifier.is_none());
}
#[test]
fn guides_create_separation_without_claiming_a_grid() {
    let p = Pixels::new(40, 24, 3, vec![0.5; 40 * 24 * 3]).unwrap();
    let s = AnalysisSettings {
        periodic: false,
        min_region_area: 1,
        guides: vec![BoundaryGuide {
            points: vec![[20., 0.], [20., 23.]],
            radius: 1.,
        }],
        ..Default::default()
    };
    let g = analysis::analyze(&p, &s, &|| false).unwrap();
    assert_ne!(g.labels[12 * 40 + 5], g.labels[12 * 40 + 35]);
}
#[test]
fn invalid_inputs_are_rejected_before_work() {
    let p = separator(16, 16);
    for s in [
        AnalysisSettings {
            analysis_limit: 0,
            ..Default::default()
        },
        AnalysisSettings {
            analysis_limit: 1025,
            ..Default::default()
        },
        AnalysisSettings {
            edge_threshold: f32::NAN,
            ..Default::default()
        },
        AnalysisSettings {
            seeds: vec![Seed { x: 16, y: 0, id: 1 }],
            ..Default::default()
        },
        AnalysisSettings {
            seeds: vec![Seed { x: 0, y: 0, id: 0 }],
            ..Default::default()
        },
        AnalysisSettings {
            guides: vec![BoundaryGuide {
                points: vec![[f32::NAN, 0.], [1., 1.]],
                radius: 1.,
            }],
            ..Default::default()
        },
    ] {
        assert!(analysis::analyze(&p, &s, &|| false).is_err());
    }
}
#[test]
fn graph_edits_are_atomic_cow_and_ids_stable() {
    let original = seeded();
    let group = graph::edit(&original, &json!({"type":"group","name":"course"})).unwrap();
    assert!(Arc::ptr_eq(&original.labels, &group.labels));
    let gid = group.groups[0].id;
    let renamed = graph::edit(
        &group,
        &json!({"type":"region","id":7,"name":"left","group":gid,"role":"appearance"}),
    )
    .unwrap();
    assert!(Arc::ptr_eq(&original.labels, &renamed.labels));
    assert_eq!(
        renamed.regions.iter().find(|r| r.id == 7).unwrap().role,
        RegionRole::Appearance
    );
    let split = graph::edit(
        &renamed,
        &json!({"type":"split","id":7,"points":[[6,6],[8,6]],"radius":2}),
    )
    .unwrap();
    let child = *split.labels.get(6 * 48 + 6).unwrap();
    assert_ne!(child, 7);
    assert!(!Arc::ptr_eq(&renamed.labels, &split.labels));
    assert_eq!(renamed.labels[6 * 48 + 6], 7);
    let merged = graph::edit(&split, &json!({"type":"merge","ids":[7,child],"target":7})).unwrap();
    assert_eq!(merged.labels[6 * 48 + 6], 7);
    assert!(graph::edit(&merged, &json!({"type":"region","id":7,"group":999})).is_err());
    assert_eq!(original, seeded());
    let round: PatternGraph =
        serde_json::from_slice(&serde_json::to_vec(&merged).unwrap()).unwrap();
    assert_eq!(merged, round);
}
#[test]
fn locked_regions_and_overlap_cycles_are_protected() {
    let g = graph::edit(&seeded(), &json!({"type":"region","id":7,"locked":true})).unwrap();
    assert!(
        graph::edit(
            &g,
            &json!({"type":"paint","id":19,"points":[[8,16]],"radius":3})
        )
        .is_err()
    );
    assert!(graph::edit(&g, &json!({"type":"merge","ids":[7,19],"target":19})).is_err());
    assert!(
        graph::edit(
            &g,
            &json!({"type":"split","id":7,"points":[[8,16]],"radius":2})
        )
        .is_err()
    );
    let a = graph::edit(
        &g,
        &json!({"type":"overlap","upper":7,"lower":19,"rect":[1,1,40,25],"height":0.2}),
    )
    .unwrap();
    assert!(
        graph::edit(
            &a,
            &json!({"type":"overlap","upper":19,"lower":7,"rect":[1,1,40,25],"height":0.2})
        )
        .is_err()
    );
    assert_eq!(
        graph::edit(&a, &json!({"type":"remove_overlap","index":0}))
            .unwrap()
            .overlaps
            .len(),
        0
    );
    assert!(
        graph::edit(
            &g,
            &json!({"type":"paint","id":19,"points":[[-1,16]],"radius":3})
        )
        .is_err()
    );
}
#[test]
fn invalid_graphs_and_actions_are_rejected_without_mutating_planes() {
    let g = seeded();
    let mut bad = g.clone();
    bad.confidence = Arc::new(vec![f32::NAN; 48 * 32]);
    assert!(graph::validate(&bad).is_err());
    let mut bad = g.clone();
    bad.next_id = 7;
    assert!(graph::validate(&bad).is_err());
    let mut bad = g.clone();
    bad.overlaps.push(Overlap {
        upper: 7,
        lower: 999,
        rect: [0, 0, 4, 4],
        height: 0.1,
    });
    assert!(graph::validate(&bad).is_err());
    for action in [
        json!({"type":"paint","id":999,"points":[[1,1]],"radius":2}),
        json!({"type":"split","id":7,"points":[],"radius":1}),
        json!({"type":"merge","ids":[7,7],"target":7}),
        json!({"type":"region","id":7,"modifier":{"amplitude":-1}}),
        json!({"type":"region","id":7,"unexpected":true}),
        json!({"type":"remove_overlap","index":0}),
    ] {
        assert!(graph::edit(&g, &action).is_err());
    }
    assert_eq!(g, seeded());
    let painted = graph::edit(
        &g,
        &json!({"type":"paint","id":0,"points":[[5,5]],"radius":1}),
    )
    .unwrap();
    assert_eq!(painted.labels[5 * 48 + 5], 0);
    graph::validate(&painted).unwrap();
}

#[test]
fn graph_modifiers_use_the_same_bounds_as_generation() {
    let g = seeded();
    for modifier in [
        json!({"amplitude":1.01}),
        json!({"elevation":-0.01}),
        json!({"detail":1.01}),
        json!({"tilt":[0,1.01]}),
        json!({"bevel":1025}),
        json!({"line_weight":4.01}),
    ] {
        assert!(
            graph::edit(&g, &json!({"type":"region","id":7,"modifier":modifier})).is_err(),
            "accepted unsupported modifier {modifier}"
        );
    }
    let graph = graph::edit(
        &g,
        &json!({"type":"region","id":7,"modifier":{"amplitude":1,"elevation":0,"line_weight":4}}),
    )
    .unwrap();
    validate_modifier(
        graph
            .regions
            .iter()
            .find(|r| r.id == 7)
            .unwrap()
            .modifier
            .as_ref()
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn overlap_heights_match_generation_units() {
    let g = seeded();
    for height in [-0.01, 1.01] {
        assert!(
            graph::edit(
                &g,
                &json!({"type":"overlap","upper":7,"lower":19,"rect":[0,0,40,25],"height":height})
            )
            .is_err()
        );
    }
}

#[test]
fn real_roof_has_observed_piece_separation_and_local_relief() {
    let p = Pixels::decode(include_bytes!("../assets/kit/Roof.png")).unwrap();
    let settings = ReconstructionSettings {
        analysis: AnalysisSettings {
            family: MaterialFamily::Roof,
            ..Default::default()
        },
        modifier: RegionModifier {
            profile: ShapeProfile::Roof,
            ..Default::default()
        },
        ..Default::default()
    };
    let graph = analysis::analyze(&p, &settings.analysis, &|| false).unwrap();
    assert!(
        graph.regions.len() > 8,
        "observed roof course boundaries collapsed to {} region(s)",
        graph.regions.len()
    );
    assert!(
        graph.evidence.spacing.iter().flatten().all(|p| *p > 12.),
        "three-pixel filtering width is not observed roof course spacing: {:?}",
        graph.evidence.spacing
    );
    assert_eq!(
        graph,
        analysis::analyze(&p, &settings.analysis, &|| false).unwrap()
    );
    let bundle = relief::generate(&p, &graph, &settings, &[], None, None, &|| false).unwrap();
    let mut ranges = std::collections::BTreeMap::<u32, (f32, f32)>::new();
    for (id, height) in graph.labels.iter().zip(&bundle.height.data) {
        let e = ranges.entry(*id).or_insert((*height, *height));
        e.0 = e.0.min(*height);
        e.1 = e.1.max(*height);
    }
    assert!(
        ranges
            .values()
            .filter(|(low, high)| high - low > 0.03)
            .count()
            > 3
    );
}

#[test]
fn repeated_courses_report_observed_period_not_filter_radius() {
    let mut p = Pixels::new(192, 96, 3, vec![0.; 192 * 96 * 3]).unwrap();
    for y in 0..96 {
        for x in 0..192 {
            let c = if x / 24 % 2 == 0 { 0.2 } else { 0.8 };
            for channel in 0..3 {
                p.data[(y * 192 + x) * 3 + channel] = c;
            }
        }
    }
    let g = analysis::analyze(
        &p,
        &AnalysisSettings {
            family: MaterialFamily::Wood,
            periodic: true,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    let spacing =
        g.evidence.spacing[0].expect("strong repeated boundaries should yield period evidence");
    assert!(
        (21. ..=27.).contains(&spacing),
        "reported filter-radius artifact {spacing}"
    );
    let blank = Pixels::new(192, 96, 3, vec![0.5; 192 * 96 * 3]).unwrap();
    let g = analysis::analyze(
        &blank,
        &AnalysisSettings {
            family: MaterialFamily::Roof,
            expected_columns: Some(8),
            expected_rows: Some(4),
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(
        g.regions.len(),
        1,
        "unsupported counts must not create a grid"
    );
}

#[test]
fn repaired_brush_maps_raster_pixels_without_a_connecting_diagonal() {
    let g = seeded();
    let repair = Repair {
        rect: [0, 0, 8, 32],
        offset: [32, 0],
        region: None,
    };
    let edited = graph::edit_repaired(
        &g,
        &[repair],
        &json!({"type":"paint","id":7,"points":[[6,8],[10,8]],"radius":1}),
        &|| false,
    )
    .unwrap();
    assert_eq!(edited.labels[8 * 48 + 39], 7);
    assert_eq!(
        edited.labels[8 * 48 + 28],
        19,
        "mapped brush islands must not be joined by a source-space line"
    );
    assert_eq!(edited.labels[8 * 48 + 40], 19);
    let repair = Repair {
        rect: [16, 0, 32, 16],
        offset: [8, 0],
        region: Some(19),
    };
    let edited = graph::edit_repaired(
        &g,
        &[repair],
        &json!({"type":"split","id":7,"points":[[20,8]],"radius":1}),
        &|| false,
    )
    .unwrap();
    assert_ne!(edited.labels[8 * 48 + 20], 7);
    assert_eq!(
        edited.labels[8 * 48 + 28],
        19,
        "unselected repair target stays at its own original coordinate"
    );
}

#[test]
fn repaired_brush_composes_overlaps_and_periodic_donors() {
    let g = seeded();
    let repairs = [
        Repair {
            rect: [0, 0, 8, 16],
            offset: [24, 0],
            region: None,
        },
        Repair {
            rect: [8, 0, 16, 16],
            offset: [-8, 0],
            region: None,
        },
    ];
    let edited = graph::edit_repaired(
        &g,
        &repairs,
        &json!({"type":"paint","id":7,"points":[[10,8]],"radius":0}),
        &|| false,
    )
    .unwrap();
    assert_eq!(edited.labels[8 * 48 + 26], 7);
    assert_eq!(edited.labels[8 * 48 + 27], 19);
    let mut periodic = g.clone();
    periodic.periodic = true;
    graph::rebuild(&mut periodic).unwrap();
    let repair = Repair {
        rect: [44, 0, 48, 16],
        offset: [8, 0],
        region: None,
    };
    let edited = graph::edit_repaired(
        &periodic,
        &[repair.clone()],
        &json!({"type":"split","id":7,"points":[[46,8]],"radius":0}),
        &|| false,
    )
    .unwrap();
    assert_ne!(edited.labels[8 * 48 + 6], 7);
    assert_eq!(edited.labels[8 * 48 + 46], 19);
    assert!(
        graph::edit_repaired(
            &g,
            &[repair],
            &json!({"type":"paint","id":7,"points":[[46,8]],"radius":0}),
            &|| false
        )
        .is_err()
    );
    assert!(
        graph::edit_repaired(
            &g,
            &repairs,
            &json!({"type":"paint","id":7,"points":[[10,8]],"radius":0}),
            &|| true
        )
        .unwrap_err()
        .contains("cancel")
    );
}

#[test]
fn repaired_brush_protects_locked_donor_identity() {
    let g = graph::edit(&seeded(), &json!({"type":"region","id":19,"locked":true})).unwrap();
    let repair = Repair {
        rect: [0, 0, 8, 16],
        offset: [24, 0],
        region: None,
    };
    assert!(
        graph::edit_repaired(
            &g,
            &[repair],
            &json!({"type":"paint","id":7,"points":[[2,8]],"radius":1}),
            &|| false
        )
        .unwrap_err()
        .contains("locked")
    );
    assert_eq!(g.labels[8 * 48 + 26], 19);
}
#[test]
fn four_k_output_has_original_dimensions_with_bounded_analysis() {
    let p = separator(4096, 4096);
    let s = AnalysisSettings {
        analysis_limit: 128,
        min_region_area: 1,
        periodic: false,
        seeds: vec![
            Seed {
                x: 4,
                y: 2048,
                id: 3,
            },
            Seed {
                x: 4090,
                y: 2048,
                id: 9,
            },
        ],
        ..Default::default()
    };
    let g = analysis::analyze(&p, &s, &|| false).unwrap();
    assert_eq!((g.width, g.height), (4096, 4096));
    assert_eq!(g.labels.len(), 4096 * 4096);
    assert_eq!(g.labels[2048 * 4096 + 2047], 3);
    assert_eq!(g.labels[2048 * 4096 + 2048], 9);
    graph::validate(&g).unwrap();
}
