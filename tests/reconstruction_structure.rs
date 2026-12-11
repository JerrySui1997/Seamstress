//! Physical-piece truth is authored before colour. Paint and grain never define IDs.
use std::collections::{BTreeMap, BTreeSet};
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{AnalysisSettings, MaterialFamily, PatternGraph, RegionRole, analysis, graph},
};

const W: usize = 240;
const H: usize = 192;

struct Fixture {
    image: Pixels,
    // Zero means a deliberately excluded joint/border neighbourhood.
    interior: Vec<u32>,
}

fn joint(k: usize, y: f32, width: f32) -> f32 {
    k as f32 * width + (y / H as f32 - 0.5) * 5.0 + 2.2 * (y * 0.025 + k as f32 * 0.7).sin()
}

fn fixture(roof: bool, painted: bool) -> Fixture {
    let columns = if roof { 4 } else { 5 };
    let width = W as f32 / columns as f32;
    let mut data = Vec::with_capacity(W * H * 3);
    let mut interior = Vec::with_capacity(W * H);
    for y in 0..H {
        for x in 0..W {
            let xf = x as f32 + 0.5;
            let yf = y as f32 + 0.5;
            let col = (1..columns).filter(|&k| xf > joint(k, yf, width)).count();
            let left = if col == 0 { 0.0 } else { joint(col, yf, width) };
            let right = if col + 1 == columns {
                W as f32
            } else {
                joint(col + 1, yf, width)
            };
            let u = (xf - left) / (right - left);
            let longitudinal = (1..columns)
                .map(|k| (xf - joint(k, yf, width)).abs())
                .fold(f32::INFINITY, f32::min);
            // Each roof column owns its own course origin. A global row grid is wrong.
            let offset = [0.0, 17.0, -9.0, 9.0][col % 4];
            let curved_y = yf - offset - 3.0 * (u * std::f32::consts::PI).sin();
            let course = (curved_y / 48.0).floor() as i32;
            let v = if roof {
                curved_y.rem_euclid(48.0) / 48.0
            } else {
                yf / H as f32
            };
            let transverse = if roof {
                v.min(1.0 - v) * 48.0
            } else {
                f32::INFINITY
            };
            let distance = longitudinal.min(transverse);
            let truth = if roof {
                1 + col as u32 * 8 + (course + 1) as u32
            } else {
                col as u32 + 1
            };
            interior.push(
                if distance > 4.0 && x > 3 && x < W - 4 && y > 3 && y < H - 4 {
                    truth
                } else {
                    0
                },
            );

            // Identical base paint on every face: colour clustering cannot separate neighbours.
            let mut colour = [0.58 + 0.045 * u, 0.48 + 0.03 * u, 0.35 + 0.02 * u];
            if painted && distance > 7.0 {
                // Non-repeating bounded marks; their strong edges are unrelated to topology.
                let centre =
                    0.38 + 0.10 * ((col * 7 + course.unsigned_abs() as usize) as f32).sin();
                let dark_blob = ((u - centre) / 0.21).powi(2)
                    + ((v - 0.33) / if roof { 0.22 } else { 0.12 }).powi(2)
                    < 1.0;
                let light_blob = ((u - 0.68) / 0.18).powi(2)
                    + ((v - 0.70) / if roof { 0.18 } else { 0.14 }).powi(2)
                    < 1.0;
                if dark_blob {
                    colour = [0.12, 0.17, 0.21];
                }
                if light_blob {
                    colour = [0.94, 0.87, 0.69];
                }
                // Short curved grain marks, never continuous face-to-face joints.
                let grain = (u * 43.0 + 1.6 * (v * 19.0).sin()).sin();
                if grain > 0.91 && (0.15..0.83).contains(&v) {
                    for channel in &mut colour {
                        *channel *= 0.24;
                    }
                }
            }
            // A narrow continuous joint with less contrast than either internal paint edge.
            if distance < 1.6 {
                colour = [0.30, 0.25, 0.19];
            }
            data.extend_from_slice(&colour);
        }
    }
    Fixture {
        image: Pixels::new(W, H, 3, data).unwrap(),
        interior,
    }
}

fn transpose(f: &Fixture) -> Fixture {
    let mut data = vec![0.0; W * H * 3];
    let mut interior = vec![0; W * H];
    for y in 0..H {
        for x in 0..W {
            let source = y * W + x;
            let dest = x * H + y;
            interior[dest] = f.interior[source];
            data[dest * 3..dest * 3 + 3].copy_from_slice(&f.image.data[source * 3..source * 3 + 3]);
        }
    }
    Fixture {
        image: Pixels::new(H, W, 3, data).unwrap(),
        interior,
    }
}

fn analyze(f: &Fixture, family: MaterialFamily) -> PatternGraph {
    analysis::analyze(
        &f.image,
        &AnalysisSettings {
            family,
            periodic: false,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap()
}

/// Compute overlap only on authored safe interiors. The same predicted ID cannot
/// explain two physical pieces; matching neither assumes numeric ID nor region count.
fn assert_piece_quality(f: &Fixture, graph: &PatternGraph) {
    graph::validate(graph).unwrap();
    assert_eq!((graph.width, graph.height), (f.image.width, f.image.height));
    let mut overlap = BTreeMap::<u32, BTreeMap<u32, usize>>::new();
    let mut predicted_area = BTreeMap::<u32, usize>::new();
    for (&truth, &prediction) in f.interior.iter().zip(graph.labels.iter()) {
        if truth != 0 {
            *overlap
                .entry(truth)
                .or_default()
                .entry(prediction)
                .or_default() += 1;
            *predicted_area.entry(prediction).or_default() += 1;
        }
    }
    let mut matched = BTreeSet::new();
    let mut failures = vec![];
    let mut measurements = vec![];
    for (piece, counts) in overlap {
        let area: usize = counts.values().sum();
        let (&id, &intersection) = counts
            .iter()
            .max_by_key(|(id, area)| (**area, std::cmp::Reverse(**id)))
            .unwrap();
        let predicted = predicted_area[&id];
        let recall = intersection as f64 / area as f64;
        let purity = intersection as f64 / predicted as f64;
        let iou = intersection as f64 / (area + predicted - intersection) as f64;
        let distinct = matched.insert(id);
        measurements.push(serde_json::json!({"piece":piece,"label":id,"interior_pixels":area,"recall":recall,"purity":purity,"iou":iou,"distinct":distinct}));
        if recall < 0.88 || purity < 0.90 || iou < 0.80 || !distinct {
            failures.push(format!("piece {piece}: id={id}, recall={recall:.3}, purity={purity:.3}, IoU={iou:.3}, distinct={distinct}"));
        }
    }
    println!(
        "STRUCTURE_QUALITY {}",
        serde_json::json!({"dimensions":[graph.width,graph.height],"family":graph.family,"predicted_regions":graph.regions.len(),"truth_pieces":measurements.len(),"per_piece":measurements,"minimum_required":{"recall":0.88,"purity":0.90,"iou":0.80}})
    );
    assert!(
        failures.is_empty(),
        "physical-piece consistency failed ({} predicted regions):\n{}",
        graph.regions.len(),
        failures.join("\n")
    );
}

#[test]
fn wood_ids_follow_whole_drifting_planks_across_stronger_paint_and_grain() {
    let fixture = fixture(false, true);
    let original = fixture.image.clone();
    let graph = analyze(&fixture, MaterialFamily::Wood);
    assert_eq!(fixture.image, original);
    assert_piece_quality(&fixture, &graph);
    assert_eq!(graph, analyze(&fixture, MaterialFamily::Wood));
}

#[test]
fn roof_ids_follow_independent_staggered_curved_eaves_across_paint() {
    let fixture = fixture(true, true);
    assert_piece_quality(&fixture, &analyze(&fixture, MaterialFamily::Roof));
}

#[test]
fn wood_piece_quality_survives_axis_transposition() {
    let fixture = transpose(&fixture(false, true));
    assert_piece_quality(&fixture, &analyze(&fixture, MaterialFamily::Wood));
}

#[test]
fn roof_piece_quality_survives_axis_transposition() {
    let fixture = transpose(&fixture(true, true));
    assert_piece_quality(&fixture, &analyze(&fixture, MaterialFamily::Roof));
}

#[test]
fn native_resolution_structural_lift_does_not_follow_stronger_paint_edges() {
    let small = fixture(false, true);
    let scale = 6;
    let (width, height) = (W * scale, H * scale);
    let mut data = Vec::with_capacity(width * height * 3);
    let mut interior = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let index = (y / scale) * W + x / scale;
            data.extend_from_slice(&small.image.data[index * 3..index * 3 + 3]);
            interior.push(small.interior[index]);
        }
    }
    // Both native sides exceed the default 1024-pixel analysis cap.
    let fixture = Fixture {
        image: Pixels::new(width, height, 3, data).unwrap(),
        interior,
    };
    assert_piece_quality(&fixture, &analyze(&fixture, MaterialFamily::Wood));
}

#[test]
fn paint_without_supported_joint_network_does_not_mint_raised_pieces() {
    let mut image = Pixels::new(W, H, 3, vec![0.56; W * H * 3]).unwrap();
    for y in 0..H {
        for x in 0..W {
            let a = ((x as f32 - 75.0) / 50.0).powi(2) + ((y as f32 - 65.0) / 35.0).powi(2) < 1.0;
            let b = ((x as f32 - 170.0) / 38.0).powi(2) + ((y as f32 - 135.0) / 42.0).powi(2) < 1.0;
            if a || b {
                image.data[(y * W + x) * 3..(y * W + x) * 3 + 3].copy_from_slice(if a {
                    &[0.11, 0.23, 0.38]
                } else {
                    &[0.94, 0.77, 0.35]
                });
            }
        }
    }
    let fixture = Fixture {
        image,
        interior: vec![1; W * H],
    };
    for family in [MaterialFamily::Wood, MaterialFamily::Roof] {
        let graph = analyze(&fixture, family);
        // None inherits the normal relief modifier; it does not mean flat.
        let raised = graph
            .regions
            .iter()
            .filter(|r| {
                r.role == RegionRole::Structural
                    && r.modifier.as_ref().is_none_or(|m| m.amplitude > 0.0)
            })
            .count();
        assert!(
            raised <= 1,
            "{family:?} invented {raised} raised pieces from bounded paint islands"
        );
    }
}

fn native(name: &str, family: MaterialFamily) -> PatternGraph {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/kit")
        .join(format!("{name}.png"));
    let image = Pixels::decode(&std::fs::read(path).unwrap()).unwrap();
    analysis::analyze(
        &image,
        &AnalysisSettings {
            family,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap()
}

#[test]
fn native_wood_visually_identified_board_witnesses_cross_paint_without_crossing_joints() {
    // Local witnesses from the supplied 619x619 source, not ground truth for its whole image.
    let graph = native("Wood", MaterialFamily::Wood);
    let mut boards = BTreeSet::new();
    for (x, cross_paint) in [
        (30, [70, 90]),
        (170, [140, 220]),
        (300, [280, 335]),
        (430, [390, 470]),
        (560, [540, 590]),
    ] {
        let id = graph.labels[80 * graph.width + x];
        for y in [270, 520] {
            assert_eq!(
                id,
                graph.labels[y * graph.width + x],
                "one visible Wood board split across paint at x={x}, y={y}"
            );
        }
        for other_x in cross_paint {
            assert_eq!(
                id,
                graph.labels[270 * graph.width + other_x],
                "one visible Wood board split across its painted width at x={other_x}"
            );
        }
        assert!(
            boards.insert(id),
            "visible neighbouring Wood boards merged at x={x}"
        );
    }
}

#[test]
fn native_roof_local_tile_witnesses_preserve_faces_and_separate_eaves() {
    // These point pairs lie safely inside three visible tiles in the native source.
    let graph = native("Roof", MaterialFamily::Roof);
    let label = |x: usize, y: usize| graph.labels[y * graph.width + x];
    assert_eq!(
        label(20, 70),
        label(40, 100),
        "left tile fragmented by shading"
    );
    assert_eq!(
        label(150, 130),
        label(175, 158),
        "ochre tile fragmented by paint"
    );
    assert_eq!(
        label(150, 195),
        label(175, 235),
        "purple tile fragmented by paint"
    );
    assert_ne!(
        label(150, 150),
        label(150, 210),
        "visible transverse eave did not separate courses"
    );
    assert_ne!(
        label(90, 155),
        label(150, 155),
        "visible longitudinal joint did not separate columns"
    );
    // The cropped rightmost column has a visible eave near y=220 and its
    // longitudinal joint drifts toward, then leaves, the right image edge.
    assert_ne!(
        label(570, 180),
        label(610, 180),
        "visible rightmost longitudinal joint did not separate the cropped column"
    );
    assert_ne!(
        label(610, 180),
        label(610, 260),
        "right-edge partial tiles merged across the visible upper eave"
    );
    assert_ne!(
        label(610, 260),
        label(600, 350),
        "cropped right-edge tile merged into the lower neighbouring tile"
    );
}
