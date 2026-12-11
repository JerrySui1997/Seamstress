//! Offline verification tool. Each case runs in a fresh process to isolate memory peaks.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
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

#[cfg(windows)]
fn memory() -> Value {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        faults: u32,
        peak_working: usize,
        working: usize,
        peak_paged: usize,
        paged: usize,
        peak_nonpaged: usize,
        nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            counters: *mut Counters,
            size: u32,
        ) -> i32;
    }
    let mut c = Counters::default();
    c.cb = std::mem::size_of::<Counters>() as u32;
    if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } == 0 {
        return json!({"available":false});
    }
    json!({"available":true,"working_set_bytes":c.working,"private_bytes":c.private,"peak_working_set_bytes":c.peak_working,"peak_commit_bytes":c.peak_pagefile,"method":"Windows GetProcessMemoryInfo PROCESS_MEMORY_COUNTERS_EX; peak_commit is PeakPagefileUsage, not sampled peak PrivateUsage"})
}
#[cfg(not(windows))]
fn memory() -> Value {
    json!({"available":false,"reason":"Windows process counters not available"})
}
fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn save(path: &Path, p: &Pixels) -> Result<(), String> {
    fs::write(path, p.png()?).map_err(|e| e.to_string())
}
fn family(name: &str) -> MaterialFamily {
    match name {
        "Roof" => MaterialFamily::Roof,
        "Brick" | "Paving" | "Stone" | "Trim" | "synthetic" | "synthetic4k" => {
            MaterialFamily::Masonry
        }
        "Reed" => MaterialFamily::Weave,
        "Wood" | "Sage" => MaterialFamily::Wood,
        _ => MaterialFamily::Continuous,
    }
}
fn profile(family: MaterialFamily) -> ShapeProfile {
    match family {
        MaterialFamily::Roof => ShapeProfile::Roof,
        MaterialFamily::Weave => ShapeProfile::Weave,
        MaterialFamily::Wood => ShapeProfile::Cylindrical,
        MaterialFamily::Continuous => ShapeProfile::Flat,
        _ => ShapeProfile::Rounded,
    }
}

/// Independent authored ground truth: 8x6 (or 8x8) smooth rectangular humps,
/// zero-slope mortar transitions, plus unrelated painted marks in rendered colour.
fn truth(x: usize, y: usize, w: usize, h: usize) -> (u32, f32, [f32; 3]) {
    let rows = if w == h { 8 } else { 6 };
    let fx = (x as f64 + 0.5) * 8. / w as f64;
    let fy = (y as f64 + 0.5) * rows as f64 / h as f64;
    let u = (fx.fract() - 0.5) / 0.465;
    let v = (fy.fract() - 0.5) / 0.465;
    if u.abs() >= 1. || v.abs() >= 1. {
        return (0, 0.2, [0., 0., 1.]);
    }
    let a = 1. - u * u;
    let b = 1. - v * v;
    let height = 0.2 + 0.3 * a * a * b * b;
    let dx = -1.2 * u * a * b * b * 8. / (w as f64 * 0.465);
    let dy = -1.2 * v * b * a * a * rows as f64 / (h as f64 * 0.465);
    let nx = -dx * w as f64 * 0.02;
    let ny = dy * w as f64 * 0.02;
    let length = (nx * nx + ny * ny + 1.).sqrt();
    (
        (fy.floor() as u32) * 8 + fx.floor() as u32 + 1,
        height as f32,
        [
            (nx / length) as f32,
            (ny / length) as f32,
            (1. / length) as f32,
        ],
    )
}
fn synthetic(w: usize, h: usize) -> Result<Pixels, String> {
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let (id, _, n) = truth(x, y, w, h);
            let rgb = if id == 0 {
                [0.08, 0.085, 0.09]
            } else {
                let lighting =
                    (0.7 + 0.3 * (-0.4 * n[0] + 0.3 * n[1] + 0.866 * n[2])).clamp(0.3, 1.);
                let tint = (id.wrapping_mul(12347) % 17) as f32 / 100.;
                let mark = if (x * 47 / w + y * 31 / h) % 13 == 0 {
                    0.75
                } else {
                    1.
                };
                [
                    (0.55 + tint) * lighting * mark,
                    (0.33 + tint * 0.5) * lighting * mark,
                    (0.2 + tint * 0.2) * lighting * mark,
                ]
            };
            data.extend_from_slice(&rgb);
        }
    }
    Pixels::new(w, h, 3, data)
}

fn angular(a: [f32; 3], b: [f32; 3]) -> f64 {
    let length = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
    let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / length;
    (dot.clamp(-1., 1.).acos() as f64).to_degrees()
}
fn metrics(height: &Pixels, normal: &Pixels, labels: Option<&[u32]>) -> Value {
    let (w, h) = (height.width, height.height);
    let n = (w * h) as f64;
    let (mut sx, mut sy, mut xx, mut xy) = (0., 0., 0., 0.);
    let mut confusion = BTreeMap::<(u32, u32), u64>::new();
    let mut pred_count = BTreeMap::<u32, u64>::new();
    let mut truth_count = BTreeMap::<u32, u64>::new();
    for y in 0..h {
        for x in 0..w {
            let (id, z, _) = truth(x, y, w, h);
            let p = height.data[y * w + x] as f64;
            let z = z as f64;
            sx += p;
            sy += z;
            xx += p * p;
            xy += p * z;
            if let Some(labels) = labels {
                let pred = labels[y * w + x];
                *confusion.entry((pred, id)).or_default() += 1;
                *pred_count.entry(pred).or_default() += 1;
                *truth_count.entry(id).or_default() += 1;
            }
        }
    }
    let slope = if xx - sx * sx / n > 1e-15 {
        (xy - sx * sy / n) / (xx - sx * sx / n)
    } else {
        0.
    };
    let offset = (sy - slope * sx) / n;
    let (mut raw, mut fitted, mut angle, mut fitted_angle) = (0., 0., 0., 0.);
    let (mut tp, mut fp, mut fn_) = (0u64, 0u64, 0u64);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (id, z, normal_truth) = truth(x, y, w, h);
            let p = height.data[i] as f64;
            raw += (p - z as f64).powi(2);
            fitted += (slope * p + offset - z as f64).powi(2);
            let q = &normal.data[i * 3..i * 3 + 3];
            let q = [q[0] * 2. - 1., q[1] * 2. - 1., q[2] * 2. - 1.];
            angle += angular(q, normal_truth);
            fitted_angle += angular(
                [q[0] * slope as f32, q[1] * slope as f32, q[2]],
                normal_truth,
            );
            if let Some(labels) = labels {
                let predicted = (x + 1 < w && labels[i] != labels[i + 1])
                    || (y + 1 < h && labels[i] != labels[i + w]);
                let actual = (x + 1 < w && id != truth(x + 1, y, w, h).0)
                    || (y + 1 < h && id != truth(x, y + 1, w, h).0);
                match (predicted, actual) {
                    (true, true) => tp += 1,
                    (true, false) => fp += 1,
                    (false, true) => fn_ += 1,
                    _ => {}
                }
            }
        }
    }
    let pairs = |v: u64| v as f64 * (v.saturating_sub(1)) as f64 * 0.5;
    let sum_pairs = confusion.values().map(|v| pairs(*v)).sum::<f64>();
    let row_pairs = pred_count.values().map(|v| pairs(*v)).sum::<f64>();
    let col_pairs = truth_count.values().map(|v| pairs(*v)).sum::<f64>();
    let expected = row_pairs * col_pairs / pairs(w as u64 * h as u64).max(1.);
    let adjusted_rand =
        (sum_pairs - expected) / ((row_pairs + col_pairs) * 0.5 - expected).max(1e-12);
    let mut majorities = BTreeMap::<u32, u64>::new();
    for ((pred, _), count) in confusion {
        let value = majorities.entry(pred).or_default();
        *value = (*value).max(count);
    }
    let precision = tp as f64 / (tp + fp).max(1) as f64;
    let recall = tp as f64 / (tp + fn_).max(1) as f64;
    json!({"height_rmse":(raw/n).sqrt(),"height_affine_rmse":(fitted/n).sqrt(),"height_affine_scale":slope,"height_affine_offset":offset,"normal_mean_degrees":angle/n,"normal_affine_scale_mean_degrees":fitted_angle/n,"label_adjusted_rand":labels.map(|_|adjusted_rand),"label_majority_purity":labels.map(|_|majorities.values().sum::<u64>()as f64/n),"boundary_precision_exact":labels.map(|_|precision),"boundary_recall_exact":labels.map(|_|recall),"boundary_f1_exact":labels.map(|_|2.*precision*recall/(precision+recall).max(1e-12)),"boundary_tolerance_pixels":0,"normal_metrics":"float normals before PNG quantization; affine variant rescales tangent slope by fitted height scale","label_metrics":"ARI is permutation invariant; majority purity alone rewards oversegmentation; report both; no manual markers or hand fixes"})
}
fn baseline(source: &Pixels, directory: &Path, is_synthetic: bool) -> Result<Value, String> {
    let mut data = Vec::with_capacity(source.width * source.height);
    for p in source.data.chunks_exact(source.channels) {
        data.push(if p.len() >= 3 {
            0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
        } else {
            p[0]
        });
    }
    let mut height = Pixels::new(source.width, source.height, 1, data)?;
    height.bits = 16;
    let normal = relief::normals_from_height(&height, 0.02, true, &|| false)?;
    save(&directory.join("baseline_height.png"), &height)?;
    save(&directory.join("baseline_normal.png"), &normal)?;
    Ok(if is_synthetic {
        metrics(&height, &normal, None)
    } else {
        json!({"ground_truth_available":false})
    })
}
fn references(directory: &Path, w: usize, h: usize) -> Result<(), String> {
    let mut labels = BufWriter::new(
        fs::File::create(directory.join("reference_ids.bin")).map_err(|e| e.to_string())?,
    );
    let mut height = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (id, z, _) = truth(x, y, w, h);
            height.push(z);
            labels
                .write_all(&id.to_le_bytes())
                .map_err(|e| e.to_string())?;
        }
    }
    labels.flush().map_err(|e| e.to_string())?;
    let mut p = Pixels::new(w, h, 1, height)?;
    p.bits = 16;
    save(&directory.join("reference_height.png"), &p)?;
    drop(p);
    let mut data = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            data.extend(truth(x, y, w, h).2.map(|v| 0.5 + 0.5 * v));
        }
    }
    save(
        &directory.join("reference_normal.png"),
        &Pixels::new(w, h, 3, data)?,
    )
}

fn child(output: &Path, name: &str, mode: &str) -> Result<(), String> {
    let start = Instant::now();
    let initial = memory();
    let is_synthetic = name.starts_with("synthetic");
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets/kit")
        .join(format!("{name}.png"));
    let encoded = if is_synthetic {
        None
    } else {
        Some(fs::read(&file).map_err(|e| e.to_string())?)
    };
    let source = if name == "synthetic4k" {
        synthetic(4096, 4096)?
    } else if is_synthetic {
        synthetic(512, 384)?
    } else {
        Pixels::decode(encoded.as_ref().unwrap())?
    };
    let original_hash = input_hash(&source);
    let source_memory = memory();
    let mut settings = ReconstructionSettings::default();
    settings.analysis.family = if mode == "auto" {
        MaterialFamily::Auto
    } else {
        family(name)
    };
    settings.modifier.profile = profile(if mode == "auto" {
        MaterialFamily::Masonry
    } else {
        family(name)
    });
    // Full default analysis cap and solve iterations, no benchmark-only reduced solve.
    let analysis_start = Instant::now();
    let graph = analysis::analyze(&source, &settings.analysis, &|| false)?;
    let analysis_seconds = analysis_start.elapsed().as_secs_f64();
    let analysis_memory = memory();
    let generation_start = Instant::now();
    let bundle = relief::generate(&source, &graph, &settings, &[], None, None, &|| false)?;
    let generation_seconds = generation_start.elapsed().as_secs_f64();
    let generation_memory = memory();
    let accuracy = if is_synthetic {
        metrics(&bundle.height, &bundle.normal, Some(&bundle.graph.labels))
    } else {
        json!({"ground_truth_available":false,"region_count_is_not_semantic_piece_accuracy":true})
    };
    let asset = if let Some(encoded) = &encoded {
        engine::import_source(name, None, encoded)?
    } else {
        engine::import_source(name, None, &source.png()?)?
    };
    let directory = output.join(name).join(mode);
    fs::create_dir_all(directory.parent().unwrap()).map_err(|e| e.to_string())?;
    let branch = ReconstructionBranch {
        enabled: true,
        input_hash: original_hash.clone(),
        stack_hash: "standalone-untouched-study".into(),
        input: asset,
        graph: Arc::new(graph),
        settings: settings.clone(),
        repairs: vec![],
        bundle: None,
    };
    let export_start = Instant::now();
    export::export_bundle(&directory, &branch, &bundle, false, 0, &|| false)?;
    let export_seconds = export_start.elapsed().as_secs_f64();
    let export_memory = memory();
    let mut report = json!({"name":name,"mode":mode,"dimensions":[source.width,source.height],"settings":settings,"family_resolved":bundle.graph.family,"evidence":bundle.graph.evidence,"regions":bundle.graph.regions.len(),"structural_regions":bundle.graph.regions.iter().filter(|r|r.role==RegionRole::Structural).count(),"appearance_regions":bundle.graph.regions.iter().filter(|r|r.role==RegionRole::Appearance).count(),"source_hash_before":original_hash,"timing":{"analysis_seconds":analysis_seconds,"generation_seconds":generation_seconds,"export_seconds":export_seconds},"bundle_metrics":bundle.metrics,"accuracy":accuracy,"memory":{"process_start":initial,"source_loaded":source_memory,"after_analysis":analysis_memory,"after_generation":generation_memory,"after_export":export_memory},"gpu_measurement":"CPU-only example; no renderer/GPU allocation exercised; 8 GB GPU compatibility unverified","artistic_acceptance":false});
    report["source_encoded_sha256_before"] = json!(branch.input.sha256);
    report["hash_semantics"] = json!(
        "source_hash_before/after hash decoded float32 samples with dimensions and channels; encoded SHA256 hashes source file bytes (synthetic is initially encoded PNG)"
    );
    let n = bundle.height.data.len() as f64;
    let sum = bundle.height.data.iter().map(|v| *v as f64).sum::<f64>();
    let sum2 = bundle
        .height
        .data
        .iter()
        .map(|v| (*v as f64).powi(2))
        .sum::<f64>();
    report["height_statistics_float"] = json!({"minimum":bundle.height.data.iter().copied().fold(f32::INFINITY,f32::min),"maximum":bundle.height.data.iter().copied().fold(f32::NEG_INFINITY,f32::max),"standard_deviation":(sum2/n-(sum/n).powi(2)).max(0.).sqrt()});
    drop(bundle);
    drop(branch);
    let baseline_start = Instant::now();
    let baseline_metrics = baseline(&source, &directory, is_synthetic)?;
    report["baseline_accuracy"] = baseline_metrics;
    report["timing"]["baseline_seconds"] = json!(baseline_start.elapsed().as_secs_f64());
    report["source_hash_after"] = json!(input_hash(&source));
    report["source_pixels_unchanged"] =
        json!(report["source_hash_before"] == report["source_hash_after"]);
    report["source_file_unchanged"] = json!(if let Some(encoded) = encoded {
        let after = fs::read(&file).map_err(|e| e.to_string())?;
        report["source_encoded_sha256_after"] = json!(format!("{:x}", Sha256::digest(&after)));
        after == encoded
    } else {
        true
    });
    let (w, h) = (source.width, source.height);
    drop(source);
    if is_synthetic {
        references(&directory, w, h)?;
    }
    report["memory"]["process_completion"] = memory();
    report["timing"]["total_seconds"] = json!(start.elapsed().as_secs_f64());
    let source_private = report["memory"]["source_loaded"]["private_bytes"]
        .as_u64()
        .unwrap_or(0);
    let generated_peak = report["memory"]["after_generation"]["peak_commit_bytes"]
        .as_u64()
        .unwrap_or(0);
    report["memory"]["reconstruction_peak_commit_above_source_private_bytes"] =
        json!(generated_peak.saturating_sub(source_private));
    report["memory"]["incremental_method"] = json!(
        "Cumulative process peak commit through generate minus current private bytes after source creation. Conservative process-delta estimate, not allocation instrumentation. Completion peak also includes export, baseline and reference verification."
    );
    write_json(&directory.join("study.json"), &report)?;
    println!(
        "STUDY {name} {mode}: {w}x{h}, {:.3}s total, {} regions",
        start.elapsed().as_secs_f64(),
        report["regions"]
    );
    Ok(())
}
fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let argument = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let output = PathBuf::from(
        argument("--output").unwrap_or_else(|| "outputs/material-reconstruction-2026-10-26".into()),
    );
    if let Some(case) = argument("--case") {
        return child(
            &output,
            &case,
            &argument("--mode").unwrap_or_else(|| "explicit".into()),
        );
    }
    if output.exists() {
        return Err("Study output already exists; choose a new --output directory".into());
    }
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut reports = vec![];
    for name in [
        "Brass",
        "Brick",
        "Iron",
        "Paving",
        "Plaster",
        "Reed",
        "Roof",
        "Sage",
        "Stone",
        "Trim",
        "Wood",
        "synthetic",
        "synthetic4k",
    ] {
        for mode in ["explicit", "auto"] {
            if name == "synthetic4k" && mode == "auto" {
                continue;
            }
            let status = Command::new(&exe)
                .arg("--output")
                .arg(&output)
                .arg("--case")
                .arg(name)
                .arg("--mode")
                .arg(mode)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("Study child failed: {name} {mode} ({status})"));
            }
            let report: Value = serde_json::from_slice(
                &fs::read(output.join(name).join(mode).join("study.json"))
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            reports.push(report);
        }
    }
    write_json(
        &output.join("study.json"),
        &json!({"algorithm":export::ALGORITHM,"cases":reports,"kit_sources":11,"kit_variants":22,"synthetic_variants":3,"process_isolation":"Each material/mode ran in a fresh native process","default_analysis_limit":1024,"default_solve_iterations":24,"source_policy":"No fixture edits; all source file bytes and decoded pixels checked before/after","gpu_acceptance":false,"artist_acceptance":false}),
    )?;
    println!("Study complete: {}", output.display());
    Ok(())
}
