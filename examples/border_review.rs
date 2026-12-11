//! Wider source-perimeter experiments prompted by native viewport review.
#[path = "support/quality.rs"]
mod quality;
use std::{io::Write, path::Path};
use texture_workshop::{
    document::{Document, Operation},
    engine,
    pixels::{MapKind, Pixels},
    recipe,
};
fn main() -> Result<(), String> {
    let arg = std::env::args()
        .nth(1)
        .ok_or("Pass the quality output directory")?;
    let root = Path::new(&arg);
    for name in ["Brass", "Iron", "Reed"] {
        let dir = root.join(name);
        let base = Document::from_json(
            &std::fs::read_to_string(dir.join("diagnosis.project.json"))
                .map_err(|e| e.to_string())?,
        )?;
        let src = engine::decode_asset(base.source.as_ref().unwrap())?;
        let sq = quality::measure(&src);
        let mut rows = vec![];
        for margin in [3, 4, 6, 8] {
            let id = format!("border-{margin}-smooth");
            let mut doc = Document {
                name: format!("{name} {id}"),
                source: base.source.clone(),
                ..Document::default()
            };
            doc.add(
                "Remove contaminated perimeter",
                Operation::Crop {
                    rect: [
                        margin,
                        margin,
                        src.width as u32 - margin,
                        src.height as u32 - margin,
                    ],
                },
            )?;
            doc.add("Periodic comparison", Operation::PeriodicSmooth)?;
            let a = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            let b = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            if a.output != b.output {
                return Err("Nondeterministic perimeter experiment".into());
            }
            let resolved = recipe::compile(&doc)?;
            if recipe::replay(&a.source, &resolved, MapKind::Colour)? != *a.output {
                return Err("Perimeter recipe mismatch".into());
            }
            if [a.output.width, a.output.height]
                != [
                    src.width - 2 * margin as usize,
                    src.height - 2 * margin as usize,
                ]
            {
                return Err("Wrong perimeter footprint".into());
            }
            let png = a.output.png()?;
            let p = Pixels::decode(&png)?;
            let q = quality::measure(&p);
            let mut mips = vec![];
            for level in 0..=3 {
                mips.push(serde_json::json!({"level":level,"quality":quality::measure(&p.mip(level,MapKind::Colour)?)}));
            }
            for (ext, bytes) in [
                ("png", png),
                ("project.json", serde_json::to_vec_pretty(&doc).unwrap()),
                ("recipe.json", serde_json::to_vec_pretty(&resolved).unwrap()),
                ("mips.json", serde_json::to_vec_pretty(&mips).unwrap()),
            ] {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dir.join(format!("{id}.{ext}")))
                    .map_err(|e| e.to_string())?
                    .write_all(&bytes)
                    .map_err(|e| e.to_string())?;
            }
            rows.push(serde_json::json!({"id":id,"size":[p.width,p.height],"quality":q,"operations":doc.active().map(|l|&l.operation).collect::<Vec<_>>(),"area_retained":(p.width*p.height) as f64/(src.width*src.height) as f64,"detail_ratio":q.gradient_rms/sq.gradient_rms,"contrast_ratio":q.luma_std/sq.luma_std,"out_of_range_samples":a.output.data.iter().filter(|v|**v<0. || **v>1.).count(),"repeat_and_recipe_exact":true}));
        }
        std::fs::write(
            dir.join("border-metrics.json"),
            serde_json::to_vec_pretty(&rows).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        println!("{name}: four wider perimeter experiments");
    }
    Ok(())
}
