//! Deterministic regression artifacts from the untouched eleven kit crops.
use std::{path::PathBuf, time::Instant};
use texture_workshop::{document::Document, engine, pixels::MapKind, presets};
fn main() -> Result<(), String> {
    let output = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("Pass a new output directory")?,
    );
    std::fs::create_dir(&output).map_err(|e| e.to_string())?;
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/kit");
    let mut paths = std::fs::read_dir(fixtures)
        .map_err(|e| e.to_string())?
        .map(|p| p.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    let mut records = vec![];
    for path in paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let asset =
            engine::import_source(&name, Some(path.to_string_lossy().into_owned()), &bytes)?;
        let mut doc = Document {
            source: Some(asset.clone()),
            ..Document::default()
        };
        let start = Instant::now();
        presets::apply(&mut doc, "painted")?;
        let result = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
        if doc.source.as_ref() != Some(&asset) {
            return Err("Source identity changed".into());
        }
        let png = result.output.png()?;
        std::fs::write(output.join(format!("{name}-painted.png")), png)
            .map_err(|e| e.to_string())?;
        let mut workflows = vec![];
        for preset in presets::catalog() {
            presets::apply(&mut doc, preset.id)?;
            let test = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            workflows.push(
                serde_json::json!({"id":preset.id,"size":[test.output.width,test.output.height]}),
            );
        }
        records.push(serde_json::json!({"material":name,"source_sha256":asset.sha256,"source_size":[result.source.width,result.source.height],"painted_size":[result.output.width,result.output.height],"seconds":start.elapsed().as_secs_f64(),"presets":workflows,"source_unchanged":std::fs::read(path).map_err(|e|e.to_string())?==bytes,"artistic_acceptance":false}));
    }
    if records.len() != 11 {
        return Err("Expected eleven kit fixtures".into());
    }
    std::fs::write(
        output.join("kit-review.json"),
        serde_json::to_vec_pretty(&records).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "Verified {} actual kit sources across five presets; artifacts {}",
        records.len(),
        output.display()
    );
    Ok(())
}
