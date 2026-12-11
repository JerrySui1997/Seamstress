//! Follow-up experiments: source-border preparation and operation ordering.
#[path = "support/quality.rs"]
mod quality;
use std::path::Path;
use texture_workshop::{
    document::{Axes, Document, Emphasis, Operation},
    engine,
    pixels::MapKind,
    recipe,
};

fn main() -> Result<(), String> {
    let root_arg = std::env::args()
        .nth(1)
        .ok_or("Pass quality_review output")?;
    let root = Path::new(&root_arg);
    if std::env::args().any(|a| a == "--mips-only") {
        let summary: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("prepared-summary.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        for asset in summary.as_array().unwrap() {
            let dir = root.join(asset["material"].as_str().unwrap());
            for row in asset["variants"].as_array().unwrap() {
                let id = row["id"].as_str().unwrap();
                let png = texture_workshop::pixels::Pixels::decode(
                    &std::fs::read(dir.join(format!("{id}.png"))).map_err(|e| e.to_string())?,
                )?;
                let mut mips = vec![];
                for level in 0..=3 {
                    mips.push(serde_json::json!({"level":level,"quality":quality::measure(&png.mip(level,MapKind::Colour)?)}));
                }
                std::fs::write(
                    dir.join(format!("{id}.mips.json")),
                    serde_json::to_vec_pretty(&mips).unwrap(),
                )
                .map_err(|e| e.to_string())?;
            }
            println!("Follow-up mips: {}", asset["material"]);
        }
        return Ok(());
    }
    let summary: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("summary.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let mut all = vec![];
    for asset in summary.as_array().unwrap() {
        let name = asset["material"].as_str().unwrap();
        let dir = root.join(name);
        let best = asset["selected"][0].as_str().unwrap();
        let best_doc = Document::from_json(
            &std::fs::read_to_string(dir.join(format!("{best}.project.json")))
                .map_err(|e| e.to_string())?,
        )?;
        let source = engine::decode_asset(best_doc.source.as_ref().unwrap())?;
        let mut records = vec![];
        let mut experiments = vec![];
        for (id, workflow, crop, smooth_before, smooth_after) in [
            ("trim-source", "diagnosis", true, false, false),
            ("trim-smooth", "diagnosis", true, false, true),
            ("trim-painted", "painted", true, false, false),
            ("trim-organic", "organic", true, false, false),
            ("trim-tuned", best, true, false, false),
            ("trim-tuned-smooth", best, true, false, true),
            ("tuned-smooth", best, false, false, true),
            ("trim-smooth-tuned", best, true, true, false),
        ] {
            let original = if workflow == best {
                best_doc.clone()
            } else {
                Document::from_json(
                    &std::fs::read_to_string(dir.join(format!("{workflow}.project.json")))
                        .map_err(|e| e.to_string())?,
                )?
            };
            let mut doc = Document {
                name: format!("{name} {id}"),
                source: original.source.clone(),
                ..Document::default()
            };
            if crop {
                doc.add(
                    "Remove 2px source perimeter for comparison",
                    Operation::Crop {
                        rect: [2, 2, (source.width - 2) as u32, (source.height - 2) as u32],
                    },
                )?;
            }
            if smooth_before {
                doc.add("Periodic comparison before cuts", Operation::PeriodicSmooth)?;
            }
            for layer in original.active() {
                doc.add(&layer.name, layer.operation.clone())?;
            }
            if smooth_after {
                doc.add("Periodic comparison after cuts", Operation::PeriodicSmooth)?;
            }
            experiments.push((id.to_string(), doc));
        }
        let mut alignment_errors = vec![];
        if matches!(name, "Roof" | "Reed" | "Brick" | "Paving") {
            let report = texture_workshop::diagnostics::analyze(&source, None)?;
            std::fs::write(
                dir.join("alignment-diagnosis.json"),
                serde_json::to_vec_pretty(&report).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            let mut geometry = vec![];
            if let Some(corners) = report.proposed_corners {
                for feather in [0, 1, 3] {
                    geometry.push((
                        format!("proposed-perspective-f{feather}"),
                        Operation::Perspective { corners },
                        feather,
                    ));
                }
            }
            if report.edges.len() >= 4 {
                let points = vec![
                    report.edges.iter().map(|e| [e.top_x, 0.]).collect(),
                    report
                        .edges
                        .iter()
                        .map(|e| [e.bottom_x, (source.height - 1) as f32])
                        .collect(),
                ];
                geometry.push((
                    "proposed-grid-f1".to_string(),
                    Operation::Grid { points },
                    1,
                ));
            }
            for (id, operation, feather) in geometry {
                let mut doc = Document {
                    name: format!("{name} {id} - unverified correspondence"),
                    source: best_doc.source.clone(),
                    ..Document::default()
                };
                doc.add("Diagnostic proposal - correspondence unverified", operation)?;
                doc.add(
                    "Structured periodic cuts",
                    Operation::Cuts {
                        overlap: [None, None],
                        axes: Axes::Both,
                        emphasis: Emphasis::Structured,
                        feather,
                        mask: None,
                    },
                )?;
                match engine::evaluate(&doc, MapKind::Colour, &|| false) {
                    Ok(_) => experiments.push((id, doc)),
                    Err(error) => alignment_errors.push(serde_json::json!({"id":id,"error":error})),
                }
            }
        }
        for (id, doc) in experiments {
            let a = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            if id == "trim-source"
                && [a.output.width, a.output.height] != [source.width - 4, source.height - 4]
            {
                return Err("The 2px-perimeter control has the wrong footprint".into());
            }
            let b = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            if a.output != b.output {
                return Err(format!("Not deterministic {name}/{id}"));
            }
            let resolved = recipe::compile(&doc)?;
            if recipe::replay(&a.source, &resolved, MapKind::Colour)? != *a.output {
                return Err(format!("Recipe mismatch {name}/{id}"));
            }
            let png = a.output.png()?;
            let exported = texture_workshop::pixels::Pixels::decode(&png)?;
            let q = quality::measure(&exported);
            let sq = quality::measure(&source);
            let row = serde_json::json!({"id":id,"operations":doc.active().map(|l|&l.operation).collect::<Vec<_>>(),
                "size":[exported.width,exported.height],"quality":q,
                "detail_ratio":q.gradient_rms/sq.gradient_rms,"contrast_ratio":q.luma_std/sq.luma_std,
                "area_retained":(exported.width*exported.height) as f64/(source.width*source.height) as f64,
                "out_of_range_samples":a.output.data.iter().filter(|v|**v<0. || **v>1.).count(),
                "repeat_and_recipe_exact":true});
            for (extension, bytes) in [
                ("png", png),
                ("project.json", serde_json::to_vec_pretty(&doc).unwrap()),
                ("recipe.json", serde_json::to_vec_pretty(&resolved).unwrap()),
            ] {
                let path = dir.join(format!("{id}.{extension}"));
                use std::io::Write;
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .map_err(|e| e.to_string())?
                    .write_all(&bytes)
                    .map_err(|e| e.to_string())?;
            }
            records.push(row);
        }
        std::fs::write(
            dir.join("prepared-metrics.json"),
            serde_json::to_vec_pretty(&records).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        all.push(serde_json::json!({"material":name,"variants":records,"alignment_rejections":alignment_errors,"proposed_correspondence_verified":false}));
        println!(
            "Prepared {name}: {} follow-up variants; {} alignment rejections",
            records.len(),
            alignment_errors.len()
        );
    }
    std::fs::write(
        root.join("prepared-summary.json"),
        serde_json::to_vec_pretty(&all).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
