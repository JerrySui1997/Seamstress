//! Verification-only native Wood/Roof study. All generated maps use the production CPU path.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Instant,
};
use texture_workshop::{
    engine,
    pixels::Pixels,
    reconstruction::{analysis, export, relief, *},
};

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

fn witnesses(name: &str, graph: &PatternGraph) -> Value {
    let label = |p: [usize; 2]| graph.labels[p[1] * graph.width + p[0]];
    let same: Vec<([usize; 2], [usize; 2])> = if name == "Wood" {
        [30, 170, 300, 430, 560]
            .into_iter()
            .flat_map(|x| [([x, 80], [x, 270]), ([x, 80], [x, 520])])
            .chain(
                [
                    (30, [70, 90]),
                    (170, [140, 220]),
                    (300, [280, 335]),
                    (430, [390, 470]),
                    (560, [540, 590]),
                ]
                .into_iter()
                .flat_map(|(x, others)| {
                    others.into_iter().map(move |other| ([x, 80], [other, 270]))
                }),
            )
            .collect()
    } else {
        vec![
            ([20, 70], [40, 100]),
            ([150, 130], [175, 158]),
            ([150, 195], [175, 235]),
        ]
    };
    let different = if name == "Wood" {
        vec![
            ([30, 270], [170, 270]),
            ([170, 270], [300, 270]),
            ([300, 270], [430, 270]),
            ([430, 270], [560, 270]),
        ]
    } else {
        vec![
            ([150, 150], [150, 210]),
            ([90, 155], [150, 155]),
            ([570, 180], [610, 180]),
            ([610, 180], [610, 260]),
            ([610, 260], [600, 350]),
        ]
    };
    let pairs = |pairs: Vec<([usize; 2], [usize; 2])>, expected_same: bool| {
        pairs.into_iter().map(|(a,b)| json!({"a":a,"b":b,"labels":[label(a),label(b)],"expected_same":expected_same,"pass":(label(a)==label(b))==expected_same})).collect::<Vec<_>>()
    };
    json!({"protocol":"Local visual witness points safely inside supplied 619x619 source faces. Not whole-image ground truth or artist approval.","same_piece":pairs(same,true),"different_piece":pairs(different,false)})
}

fn child(output: &Path, name: &str, mode: &str) -> Result<(), String> {
    if !["Wood", "Roof"].contains(&name) || !["explicit", "auto"].contains(&mode) {
        return Err("Only native Wood/Roof and explicit/auto are supported".into());
    }
    let started = Instant::now();
    let source_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets/kit")
        .join(format!("{name}.png"));
    let encoded = fs::read(&source_path).map_err(|e| e.to_string())?;
    let source = Pixels::decode(&encoded)?;
    let before = input_hash(&source);
    let file_hash = format!("{:x}", Sha256::digest(&encoded));
    let mut settings = ReconstructionSettings::default();
    settings.analysis.family = if mode == "auto" {
        MaterialFamily::Auto
    } else if name == "Wood" {
        MaterialFamily::Wood
    } else {
        MaterialFamily::Roof
    };
    let analysis_started = Instant::now();
    let graph = analysis::analyze(&source, &settings.analysis, &|| false)?;
    let analysis_seconds = analysis_started.elapsed().as_secs_f64();
    // Profile follows the inferred physical family, including conservative fallback.
    settings.modifier.profile = match graph.family {
        MaterialFamily::Wood => ShapeProfile::Cylindrical,
        MaterialFamily::Roof => ShapeProfile::Roof,
        MaterialFamily::Continuous => ShapeProfile::Flat,
        _ => ShapeProfile::Rounded,
    };
    let generation_started = Instant::now();
    let bundle = relief::generate(&source, &graph, &settings, &[], None, None, &|| false)?;
    let generation_seconds = generation_started.elapsed().as_secs_f64();
    let directory = output.join(name).join(mode);
    fs::create_dir_all(directory.parent().unwrap()).map_err(|e| e.to_string())?;
    let branch = ReconstructionBranch {
        enabled: true,
        input_hash: before.clone(),
        stack_hash: "structural-native-quality-study".into(),
        input: engine::import_source(name, None, &encoded)?,
        graph: Arc::new(graph),
        settings: settings.clone(),
        repairs: vec![],
        bundle: None,
    };
    let export_started = Instant::now();
    export::export_bundle(&directory, &branch, &bundle, false, 0, &|| false)?;
    let export_seconds = export_started.elapsed().as_secs_f64();
    let after_encoded = fs::read(&source_path).map_err(|e| e.to_string())?;
    let report = json!({
        "name":name,"mode":mode,"dimensions":[source.width,source.height],"settings":settings,
        "family_resolved":bundle.graph.family,"evidence":bundle.graph.evidence,
        "regions":bundle.graph.regions.len(),
        "structural_regions":bundle.graph.regions.iter().filter(|r|r.role==RegionRole::Structural).count(),
        "appearance_regions":bundle.graph.regions.iter().filter(|r|r.role==RegionRole::Appearance).count(),
        "unresolved_regions":bundle.graph.regions.iter().filter(|r|r.role==RegionRole::Unknown).count(),
        "source_hash_before":before,"source_hash_after":input_hash(&source),
        "source_encoded_sha256_before":file_hash,"source_encoded_sha256_after":format!("{:x}",Sha256::digest(&after_encoded)),
        "source_pixels_unchanged":before==input_hash(&source),"source_file_unchanged":encoded==after_encoded,
        "timing":{"analysis_seconds":analysis_seconds,"generation_seconds":generation_seconds,"export_seconds":export_seconds,"total_seconds":started.elapsed().as_secs_f64()},
        "bundle_metrics":bundle.metrics,"witnesses":witnesses(name,&bundle.graph),
        "accuracy":{"ground_truth_available":false,"region_count_is_not_semantic_piece_accuracy":true},
        "artistic_acceptance":false,
        "scope":"Actual CPU analysis, generation and native-resolution bundle export; no GPU/hardware or whole-kit quality claim. Synthetic truth metrics live in tests/reconstruction_structure.rs."
    });
    write_json(&directory.join("study.json"), &report)?;
    println!(
        "STRUCTURAL {name}/{mode}: {}x{}, {} regions, {:.3}s",
        source.width,
        source.height,
        bundle.graph.regions.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let arg = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let output = PathBuf::from(
        arg("--output").unwrap_or_else(|| "outputs/structural-patterns-2026-10-26".into()),
    );
    if let Some(name) = arg("--case") {
        return child(
            &output,
            &name,
            &arg("--mode").unwrap_or_else(|| "explicit".into()),
        );
    }
    if output.exists() {
        return Err("Output already exists; choose a fresh --output directory".into());
    }
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut reports = vec![];
    for name in ["Wood", "Roof"] {
        for mode in ["explicit", "auto"] {
            let status = Command::new(&executable)
                .args([
                    "--output",
                    output.to_str().ok_or("Output path must be UTF-8")?,
                    "--case",
                    name,
                    "--mode",
                    mode,
                ])
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("Native case {name}/{mode} failed: {status}"));
            }
            let report = fs::read(output.join(name).join(mode).join("study.json"))
                .map_err(|e| e.to_string())?;
            reports.push(serde_json::from_slice::<Value>(&report).map_err(|e| e.to_string())?);
        }
    }
    write_json(
        &output.join("study.json"),
        &json!({"cases":reports,"artistic_acceptance":false}),
    )
}
