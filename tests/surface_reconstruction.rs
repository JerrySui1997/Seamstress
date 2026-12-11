//! Independent geometry acceptance: supplied synthetic masks are never segmentation claims.
#[path = "../examples/support/surface_cases.rs"]
mod surface_cases;
use std::sync::Arc;
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{graph, relief, surface},
};

#[test]
fn curved_roof_body_has_a_crown_and_opposed_interior_normals() {
    let f = surface_cases::curved_roof().unwrap();
    let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let result = surface::generate(&f.graph, &p, &|| false).unwrap();
    let h = &result.height;
    let left = h.data[26 * h.width + 10];
    let centre = h.data[26 * h.width + 24];
    let right = h.data[26 * h.width + 37];
    assert!(
        centre > (left + right) * 0.5 + 0.3,
        "curved eave must create an interior crown, sampled {left}, {centre}, {right}"
    );
    let nl = result.normal.pixel(10, 26)[0] * 2. - 1.;
    let nr = result.normal.pixel(37, 26)[0] * 2. - 1.;
    assert!(
        nl * nr < -0.001,
        "opposed curved-body normals away from seams: {nl}, {nr}"
    );
}

#[test]
fn supplied_nonrectangular_cases_keep_layout_and_truth_separate_from_paint() {
    let cases = surface_cases::cases().unwrap();
    assert_eq!(cases[0].name, "Roof");
    assert!(cases[0].truth.is_none());
    for f in &cases[1..] {
        assert_eq!(f.graph.regions.len(), 6);
        assert!(f.notes.iter().any(|n| n.contains("layout provided")));
        assert!(
            f.notes
                .iter()
                .any(|n| n.contains("not automatic segmentation"))
        );
        let truth = f.truth.as_ref().unwrap();
        assert!(truth.data.iter().any(|h| *h > 5.));
        let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
        let result = surface::generate(&f.graph, &p, &|| false).unwrap();
        assert!(result.height.data.iter().any(|h| *h > 1.));
        assert!(
            p.evidence
                .iter()
                .any(|e| e.to_lowercase().contains("prior")),
            "compact silhouette needs an explicit shape prior"
        );
    }
}

#[test]
fn supplied_layout_surface_is_invariant_to_unrelated_repainting() {
    let f = surface_cases::curved_roof().unwrap();
    let paint = Pixels::new(
        f.source.width,
        f.source.height,
        3,
        (0..f.source.data.len())
            .map(|i| if i % 7 < 3 { 0.98 } else { 0.01 })
            .collect(),
    )
    .unwrap();
    let a = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let b = surface::propose(&paint, &f.graph, None, &|| false).unwrap();
    assert_eq!(a.prototype.control, b.prototype.control);
    assert_eq!(
        surface::generate(&f.graph, &a, &|| false)
            .unwrap()
            .height
            .data,
        surface::generate(&f.graph, &b, &|| false)
            .unwrap()
            .height
            .data
    );
}

fn transpose(p: &Pixels) -> Pixels {
    let mut out = vec![0.; p.data.len()];
    for y in 0..p.height {
        for x in 0..p.width {
            let from = (y * p.width + x) * p.channels;
            let to = (x * p.height + y) * p.channels;
            out[to..to + p.channels].copy_from_slice(&p.data[from..from + p.channels]);
        }
    }
    Pixels::new(p.height, p.width, p.channels, out).unwrap()
}
#[test]
fn cross_section_orientation_survives_axis_transposition() {
    let f = surface_cases::curved_roof().unwrap();
    let mut g = f.graph.clone();
    let mut labels = vec![0; g.labels.len()];
    for y in 0..g.height {
        for x in 0..g.width {
            labels[x * g.height + y] = g.labels[y * g.width + x];
        }
    }
    std::mem::swap(&mut g.width, &mut g.height);
    g.labels = Arc::new(labels);
    g.evidence.orientation = 0.;
    graph::rebuild(&mut g).unwrap();
    let a = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let b = surface::propose(
        &transpose(&f.source),
        &g,
        Some(a.representative_id),
        &|| false,
    )
    .unwrap();
    let ha = transpose(&surface::generate(&f.graph, &a, &|| false).unwrap().height);
    let hb = surface::generate(&g, &b, &|| false).unwrap().height;
    let error = ha
        .data
        .iter()
        .zip(&hb.data)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f32::max);
    assert!(
        error < 0.05,
        "transposed geometry changed by {error} source texels"
    );
}

#[test]
fn representative_control_change_reaches_multiple_ids_without_relabelling() {
    let f = surface_cases::curved_roof().unwrap();
    let labels = f.graph.labels.clone();
    let mut p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let ids = p.instances.iter().map(|i| i.id).collect::<Vec<_>>();
    let a = surface::generate(&f.graph, &p, &|| false).unwrap();
    for row in &mut p.prototype.control {
        row[1] += 0.1;
        row[2] += 0.1;
    }
    let b = surface::generate(&f.graph, &p, &|| false).unwrap();
    let changed = ids
        .iter()
        .filter(|id| {
            f.graph.labels.iter().enumerate().any(|(i, label)| {
                *label == **id && (a.height.data[i] - b.height.data[i]).abs() > 1.
            })
        })
        .count();
    assert!(
        changed >= 4,
        "only {changed} IDs received the shared prototype edit"
    );
    assert_eq!(labels, f.graph.labels);
    assert_eq!(ids, p.instances.iter().map(|i| i.id).collect::<Vec<_>>());
}

#[test]
fn generated_normals_match_physical_texel_derivatives_and_depth_gain() {
    let f = surface_cases::curved_roof().unwrap();
    let mut p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let a = surface::generate(&f.graph, &p, &|| false).unwrap();
    p.prototype.depth_gain *= 2.;
    let b = surface::generate(&f.graph, &p, &|| false).unwrap();
    for (h, k) in a.height.data.iter().zip(&b.height.data) {
        assert!((k - 2. * h).abs() < 1e-4);
    }
    let w = b.height.width;
    let (x, y) = (10, 26);
    let dx = (b.height.data[y * w + x + 1] - b.height.data[y * w + x - 1]) * 0.5;
    let dy = (b.height.data[(y + 1) * w + x] - b.height.data[(y - 1) * w + x]) * 0.5;
    let inv = (dx * dx + dy * dy + 1.).sqrt().recip();
    let expected = [-dx * inv, dy * inv, inv];
    for (c, e) in expected.iter().enumerate() {
        assert!((b.normal.pixel(x, y)[c] * 2. - 1. - e).abs() < 2e-5);
    }
}

#[test]
fn malformed_controls_graph_and_cancellation_fail_cleanly() {
    let f = surface_cases::curved_roof().unwrap();
    assert!(surface::propose(&f.source, &f.graph, None, &|| true).is_err());
    let mut p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    assert!(surface::generate(&f.graph, &p, &|| true).is_err());
    p.prototype.control[2][1] = f32::NAN;
    assert!(surface::generate(&f.graph, &p, &|| false).is_err());
    let mut g = f.graph.clone();
    g.labels = Arc::new(vec![1]);
    assert!(surface::propose(&f.source, &g, None, &|| false).is_err());
    let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    assert!(surface::generate(&g, &p, &|| false).is_err());
}

#[test]
fn analytic_tilt_normal_has_source_texel_units_on_nonsquare_image() {
    let (w, h) = (64, 32);
    let height = Pixels::new(
        w,
        h,
        1,
        (0..w * h)
            .map(|i| 0.25 * (i % w) as f32 + 0.5 * (i / w) as f32)
            .collect(),
    )
    .unwrap();
    let n = relief::normals_from_height(&height, 1. / w as f32, false, &|| false).unwrap();
    let inv = (1.3125f32).sqrt().recip();
    for (actual, expected) in n.pixel(20, 10).iter().zip([-0.25 * inv, 0.5 * inv, inv]) {
        assert!((actual * 2. - 1. - expected).abs() < 1e-6);
    }
}

#[test]
fn closed_oval_silhouettes_use_low_confidence_prior_not_measured_rim_depth() {
    let cases = surface_cases::cases().unwrap();
    let f = &cases[1];
    let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    assert!(
        p.confidence <= 0.35,
        "closed oval silhouette cannot establish a measured roof-style end rim: confidence {}",
        p.confidence
    );
    assert!(
        !p.evidence
            .iter()
            .any(|e| e.contains("Measured quadratic end-contour")),
        "curvature of a full closed oval does not measure a swept crown"
    );
}

#[test]
fn actual_roof_pools_supported_rims_without_requiring_chosen_piece_to_be_unambiguous() {
    let cases = surface_cases::cases().unwrap();
    let f = &cases[0];
    let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    assert!(
        p.evidence
            .iter()
            .any(|e| e.contains("Measured quadratic end-contour")),
        "actual Roof has compatible unclipped rim support; an ambiguous representative must not erase the pool: {:?}",
        p.evidence
    );
}
