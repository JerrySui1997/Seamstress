//! Native-resolution quality experiments against the actual kit and Rust engine.
//! cargo run --release --example quality_review -- <fresh-output-directory>
#[path = "support/quality.rs"]
mod quality;
use quality::{Quality, measure};
use serde::Serialize;
use std::{path::Path, time::Instant};
use texture_workshop::{
    cuts::{self, CutStep},
    document::{Axes, Document, Emphasis, Operation},
    engine,
    pixels::{MapKind, Pixels},
    presets, recipe,
};

#[derive(Clone, Serialize)]
struct Record {
    id: String,
    operations: Vec<Operation>,
    size: [usize; 2],
    quality: Quality,
    area_retained: f64,
    detail_ratio: f64,
    contrast_ratio: f64,
    out_of_range_samples: usize,
    join_mismatch_rms: Option<f64>,
    diagnostic_rank: Option<f64>,
    seconds: f64,
}
fn emphasis(name: &str) -> Emphasis {
    match name {
        "Roof" | "Reed" | "Brick" | "Paving" => Emphasis::Structured,
        "Wood" | "Sage" => Emphasis::Directional,
        _ => Emphasis::Painted,
    }
}
fn join_error(source: &Pixels, steps: &[CutStep]) -> Result<f64, String> {
    let mut input = source.clone();
    let mut sum = 0.;
    let mut count = 0;
    for step in steps {
        for (y, x) in step.path.iter().copied().enumerate() {
            let p = |x| {
                if step.axis == Axes::Y {
                    input.pixel(y, x)
                } else {
                    input.pixel(x, y)
                }
            };
            let w = if step.axis == Axes::Y {
                input.height
            } else {
                input.width
            };
            for (a, b) in p(x).iter().zip(p(w - step.overlap + x)) {
                sum += (*a as f64 - *b as f64).powi(2);
                count += 1;
            }
        }
        input = cuts::replay(&input, std::slice::from_ref(step), MapKind::Colour)?;
    }
    Ok((sum / count.max(1) as f64).sqrt())
}
fn record(
    id: &str,
    doc: &Document,
    source: &Pixels,
    output: &Pixels,
    joins: Option<f64>,
    tuned: bool,
    seconds: f64,
) -> Result<Record, String> {
    // Evaluate the actual exported 8/16-bit, clamped pixels, not unconstrained floats.
    let exported = Pixels::decode(&output.png()?)?;
    let q = measure(&exported);
    let src = measure(source);
    let area = (output.width * output.height) as f64 / (source.width * source.height) as f64;
    let detail = q.gradient_rms / src.gradient_rms.max(1e-9);
    let score = tuned.then(|| {
        joins.unwrap() / src.gradient_rms.max(1e-9)
            + 0.35 * q.x.wrap_ratio.max(q.y.wrap_ratio)
            + 0.15 * q.x.strongest_line_ratio.max(q.y.strongest_line_ratio)
            + 0.5 * (1. - area)
            + 2. * (0.9 - detail).max(0.)
    });
    Ok(Record {
        id: id.into(),
        operations: doc.active().map(|l| l.operation.clone()).collect(),
        size: [output.width, output.height],
        quality: q,
        area_retained: area,
        detail_ratio: detail,
        contrast_ratio: measure(&exported).luma_std / src.luma_std.max(1e-9),
        out_of_range_samples: output.data.iter().filter(|v| **v < 0. || **v > 1.).count(),
        join_mismatch_rms: joins,
        diagnostic_rank: score,
        seconds,
    })
}
fn save(dir: &Path, id: &str, doc: &Document, expected: &Record) -> Result<(), String> {
    let a = engine::evaluate(doc, MapKind::Colour, &|| false)?;
    let b = engine::evaluate(doc, MapKind::Colour, &|| false)?;
    if a.output != b.output {
        return Err(format!("Nondeterministic {id}"));
    }
    let resolved = recipe::compile(doc)?;
    let replayed = recipe::replay(&a.source, &resolved, MapKind::Colour)?;
    if replayed != *a.output {
        return Err(format!("Recipe differs for {id}"));
    }
    let bytes = a.output.png()?;
    let png = Pixels::decode(&bytes)?;
    if [png.width, png.height] != expected.size {
        return Err("Export size changed".into());
    }
    std::fs::write(dir.join(format!("{id}.png")), bytes).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join(format!("{id}.project.json")),
        serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join(format!("{id}.recipe.json")),
        serde_json::to_vec_pretty(&resolved).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    let mut mips = vec![];
    for level in 0..=3 {
        mips.push(
            serde_json::json!({"level":level,"quality":measure(&png.mip(level,MapKind::Colour)?)}),
        );
    }
    std::fs::write(
        dir.join(format!("{id}.mips.json")),
        serde_json::to_vec_pretty(&mips).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    // Test real coordinate replay on a spatially varying unit normal field.
    let mut normal = a.source.as_ref().clone();
    normal.channels = 3;
    normal.data.clear();
    for y in 0..normal.height {
        for x in 0..normal.width {
            let nx = 0.25 * (x as f32 * 0.05).sin();
            let ny = 0.25 * (y as f32 * 0.07).cos();
            let nz = (1. - nx * nx - ny * ny).sqrt();
            normal
                .data
                .extend([nx * 0.5 + 0.5, ny * 0.5 + 0.5, nz * 0.5 + 0.5]);
        }
    }
    let has_smooth = doc
        .active()
        .any(|l| matches!(l.operation, Operation::PeriodicSmooth));
    match recipe::replay(&normal, &resolved, MapKind::Normal) {
        Ok(n) if !has_smooth => {
            if [n.width, n.height] != expected.size
                || n.data.as_chunks::<3>().0.iter().any(|p| {
                    (p.iter().map(|v| (v * 2. - 1.).powi(2)).sum::<f32>().sqrt() - 1.).abs() > 1e-4
                })
            {
                return Err(format!("Bad normal replay {id}"));
            }
        }
        Err(_) if has_smooth => {}
        _ => return Err(format!("Wrong companion-map semantics {id}")),
    }
    Ok(())
}
fn main() -> Result<(), String> {
    let output = std::env::args()
        .nth(1)
        .ok_or("Pass a fresh output directory")?;
    let root = Path::new(&output);
    std::fs::create_dir(root).map_err(|e| e.to_string())?;
    let mut paths = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/kit"))
        .map_err(|e| e.to_string())?
        .map(|p| p.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    if paths.len() != 11 {
        return Err("Expected eleven source assets".into());
    }
    let mut summary = vec![];
    for path in paths {
        let material = path.file_stem().unwrap().to_string_lossy().into_owned();
        let started = Instant::now();
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let asset = engine::import_source(&material, Some(path.to_string_lossy().into()), &bytes)?;
        let source = engine::decode_asset(&asset)?;
        let dir = root.join(&material);
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        let base = Document {
            name: material.clone(),
            source: Some(asset.clone()),
            ..Document::default()
        };
        let mut records = vec![];
        let mut candidates = vec![];
        for preset in presets::catalog() {
            let mut doc = base.clone();
            presets::apply(&mut doc, preset.id)?;
            let now = Instant::now();
            let result = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            let row = record(
                preset.id,
                &doc,
                &source,
                &result.output,
                None,
                false,
                now.elapsed().as_secs_f64(),
            )?;
            save(&dir, preset.id, &doc, &row)?;
            records.push(row);
        }
        for hybrid in [false, true] {
            let mut doc = base.clone();
            if hybrid {
                presets::apply(&mut doc, "painted")?;
            }
            doc.add("Periodic comparison", Operation::PeriodicSmooth)?;
            let id = if hybrid { "painted-smooth" } else { "smooth" };
            let now = Instant::now();
            let result = engine::evaluate(&doc, MapKind::Colour, &|| false)?;
            let row = record(
                id,
                &doc,
                &source,
                &result.output,
                None,
                false,
                now.elapsed().as_secs_f64(),
            )?;
            save(&dir, id, &doc, &row)?;
            records.push(row);
        }
        // Resolve cuts through the unchanged production algorithm; validate the
        // chosen documents against the full engine + compiled recipe on save.
        let mut configurations = vec![];
        for e in [
            Emphasis::Painted,
            Emphasis::Directional,
            Emphasis::Structured,
        ] {
            for f in [0, 1, 3, 6] {
                configurations.push(([None, None], e, f));
            }
        }
        for x in [0.08, 0.12, 0.20, 0.30, 0.40] {
            for y in [0.08, 0.12, 0.20, 0.30, 0.40] {
                for f in [0, 2, 6] {
                    configurations.push((
                        [
                            Some((source.width as f64 * x).round() as u32),
                            Some((source.height as f64 * y).round() as u32),
                        ],
                        emphasis(&material),
                        f,
                    ));
                }
            }
        }
        for (i, (overlap, e, f)) in configurations.into_iter().enumerate() {
            let id = format!("tune-{i:03}");
            let now = Instant::now();
            let (image, steps) = cuts::apply(&source, overlap, Axes::Both, e, f)?;
            let joins = join_error(&source, &steps)?;
            let mut doc = base.clone();
            doc.add(
                "Measured periodic cuts",
                Operation::Cuts {
                    overlap,
                    axes: Axes::Both,
                    emphasis: e,
                    feather: f,
                    mask: None,
                },
            )?;
            let row = record(
                &id,
                &doc,
                &source,
                &image,
                Some(joins),
                true,
                now.elapsed().as_secs_f64(),
            )?;
            records.push(row.clone());
            candidates.push((row, doc));
        }
        candidates.sort_by(|a, b| {
            a.0.diagnostic_rank
                .unwrap()
                .total_cmp(&b.0.diagnostic_rank.unwrap())
        });
        let mut selected = vec![];
        for (row, doc) in candidates.iter().take(5) {
            save(&dir, &row.id, doc, row)?;
            selected.push(row.id.clone());
        }
        // Exact preservation of the unblended interior for the chosen cut.
        let best = &candidates[0];
        let eval = engine::evaluate(&best.1, MapKind::Colour, &|| false)?;
        let resolved = recipe::compile(&best.1)?;
        let mut overlap = [0, 0];
        for step in &resolved.steps {
            if let recipe::Step::Cuts { steps } = step {
                for s in steps {
                    overlap[usize::from(s.axis == Axes::Y)] = s.overlap;
                }
            }
        }
        for y in overlap[1]..eval.output.height {
            for x in overlap[0]..eval.output.width {
                if source.pixel(x, y) != eval.output.pixel(x, y) {
                    return Err(format!("Interior altered: {material}"));
                }
            }
        }
        if std::fs::read(&path).map_err(|e| e.to_string())? != bytes {
            return Err("Source file changed".into());
        }
        std::fs::write(
            dir.join("metrics.json"),
            serde_json::to_vec_pretty(&records).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        let entry = serde_json::json!({"material":material,"source_sha256":asset.sha256,
            "source_size":[source.width,source.height],"candidates":records.len(),"selected":selected,
            "best_measured_cut":best.0,"source_unchanged":true,"unblended_interior_exact":true,
            "repeat_and_recipe_exact":true,"companion_normals_validated":true,
            "seconds":started.elapsed().as_secs_f64(),"artistic_acceptance":false});
        println!(
            "{}: {} candidates; top {} ({:.1}s)",
            material,
            records.len(),
            selected[0],
            started.elapsed().as_secs_f64()
        );
        summary.push(entry);
        std::fs::write(
            root.join("summary.json"),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
