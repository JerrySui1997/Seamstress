//! Independent authored surfaces. Supplied synthetic labels isolate geometry from segmentation.
use std::sync::Arc;
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{analysis, graph, *},
};

#[derive(Clone)]
pub struct SurfaceCase {
    pub name: String,
    pub source: Pixels,
    pub graph: PatternGraph,
    pub truth: Option<Pixels>,
    pub notes: Vec<String>,
}

fn layout(
    width: usize,
    height: usize,
    labels: Vec<u32>,
    family: MaterialFamily,
    orientation: f32,
) -> Result<PatternGraph, String> {
    let mut result = PatternGraph {
        width,
        height,
        family,
        periodic: false,
        labels: Arc::new(labels),
        confidence: Arc::new(vec![1.; width * height]),
        regions: vec![],
        groups: vec![],
        adjacency: vec![],
        overlaps: vec![],
        next_id: 1,
        evidence: AnalysisEvidence {
            orientation,
            spacing: [None, None],
            confidence: 1.,
            notes: vec![
                "Independently authored synthetic layout provided; no automatic segmentation claim"
                    .into(),
            ],
        },
    };
    graph::rebuild(&mut result)?;
    Ok(result)
}

/// A roof witness with curved eaves, generated independently of the surface model.
#[allow(dead_code)] // Shared support is also compiled by the lab, which uses cases().
pub fn curved_roof() -> Result<SurfaceCase, String> {
    let (w, h) = (144, 144);
    let mut labels = vec![0; w * h];
    let mut colour = vec![0.; w * h * 3];
    let mut truth = vec![0.; w * h];
    for y in 0..h {
        for x in 0..w {
            let col = x / 48;
            let u = (x % 48) as f32 / 47.;
            let arc = 6. * (std::f32::consts::PI * u).sin();
            let shifted = y as f32 - arc;
            let course = (shifted / 48.).floor() as i32;
            if (0..3).contains(&course) {
                let i = y * w + x;
                let v = shifted.rem_euclid(48.) / 48.;
                labels[i] = 1 + col as u32 * 3 + course as u32;
                truth[i] = 4.5 * (std::f32::consts::PI * u).sin() + 2. * v;
                colour[i * 3..i * 3 + 3].copy_from_slice(if (x / 9 + y / 11) % 2 == 0 {
                    &[0.85, 0.12, 0.66]
                } else {
                    &[0.13, 0.8, 0.2]
                });
            }
        }
    }
    Ok(SurfaceCase{name:"CurvedRoofWitness".into(),source:Pixels::new(w,h,3,colour)?,graph:layout(w,h,labels,MaterialFamily::Roof,std::f32::consts::FRAC_PI_2)?,truth:Some(Pixels::new(w,h,1,truth)?),notes:vec!["Synthetic curved eave layout provided; known truth is an authored surface, not recovered real roof geometry".into()]})
}

fn synthetic(motif: bool) -> Result<SurfaceCase, String> {
    let (w, h) = (240, 192);
    let mut labels = vec![0; w * h];
    let mut height = vec![0.; w * h];
    let mut colour = vec![0.; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let col = x / 80;
            let row = y / 96;
            let dx = (x % 80) as f32 - 39.5;
            let dy = (y % 96) as f32 - 47.5;
            let radius = if motif {
                let a = (dy / 34.).atan2(dx / 30.);
                0.76 + 0.19 * (5. * a).cos()
            } else {
                1.
            };
            let r = ((dx / 30.).powi(2) + (dy / 34.).powi(2)).sqrt();
            if r < radius {
                labels[i] = 1 + (row * 3 + col) as u32;
                let q = r / radius;
                height[i] = if motif {
                    5.8 * (1. - q * q).max(0.).powf(0.65) + 0.8 * (dx / 30.) * (1. - q)
                } else {
                    8.5 * (1. - q * q).max(0.).sqrt()
                };
            }
            // Strong diagonal stripes and an unrelated blob cross both pieces and gaps.
            let painted = (x + 2 * y) % 43 < 15
                || ((x as f32 - 110.) / 43.).powi(2) + ((y as f32 - 85.) / 23.).powi(2) < 1.;
            let c = if painted {
                [0.95, 0.12, 0.72]
            } else {
                [0.12, 0.68, 0.27]
            };
            colour[i * 3..i * 3 + 3].copy_from_slice(&c);
        }
    }
    Ok(SurfaceCase{name:if motif {"EmbossedMotif"} else {"RoundedStones"}.into(),source:Pixels::new(w,h,3,colour)?,graph:layout(w,h,labels,MaterialFamily::Masonry,std::f32::consts::FRAC_PI_2)?,truth:Some(Pixels::new(w,h,1,height)?),notes:vec!["Synthetic independently authored layout provided; this is not automatic segmentation".into(),"Known truth uses analytic curved surfaces independently of bicubic proposal controls; albedo is unrelated strong paint".into(),"Convexity and absolute depth are authored truth; silhouette alone cannot recover either".into()]})
}

pub fn cases() -> Result<Vec<SurfaceCase>, String> {
    let source = Pixels::decode(include_bytes!("../../assets/kit/Roof.png"))?;
    let settings = AnalysisSettings {
        family: MaterialFamily::Roof,
        ..Default::default()
    };
    let graph = analysis::analyze(&source, &settings, &|| false)?;
    Ok(vec![SurfaceCase{name:"Roof".into(),source,graph,truth:None,notes:vec!["Real Roof source; IDs come from the existing explicit Roof layout proposal, not confirmed semantic ground truth".into(),"Image contours provide 2D evidence; absolute height, crown interpretation, front/back and hidden overlap remain assumptions".into()]},synthetic(false)?,synthetic(true)?])
}
