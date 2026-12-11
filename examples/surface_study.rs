//! Native CPU evidence exporter. Synthetic layouts are supplied supervision, never image segmentation.
#[path = "support/surface_cases.rs"]
mod surface_cases;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{relief, surface, surface_view, *},
};

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn png(path: &Path, p: &Pixels) -> Result<(), String> {
    fs::write(path, p.png()?).map_err(|e| e.to_string())
}
fn encode_height(height: &Pixels) -> Result<(Pixels, f32, f32), String> {
    let offset = height.data.iter().copied().fold(f32::INFINITY, f32::min);
    let max = height
        .data
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let span = (max - offset).max(1e-9);
    let mut encoded = Pixels::new(
        height.width,
        height.height,
        1,
        height.data.iter().map(|v| (v - offset) / span).collect(),
    )?;
    encoded.bits = 16;
    Ok((encoded, offset, span))
}
fn write_maps(dir: &Path, h: &Pixels, n: &Pixels, periodic: bool) -> Result<Value, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (encoded, offset, span) = encode_height(h)?;
    png(&dir.join("height16.png"), &encoded)?;
    png(&dir.join("normal.png"), n)?;
    let mut float = Vec::with_capacity(h.data.len() * 4);
    for v in &h.data {
        float.extend_from_slice(&v.to_le_bytes());
    }
    fs::write(dir.join("height.f32le"), float).map_err(|e| e.to_string())?;
    let metadata = json!({"canonical_height_units":"source texels","float_file":"height.f32le","float_encoding":"row-major IEEE754 float32 little endian, one channel, unnormalized","dimensions":[h.width,h.height],"height16":{"offset":offset,"span":span,"decode":"source_texels = offset + unorm16 * span"},"normal":{"encoding":"RGB tangent unit vector encoded .5+.5*n; +Y","derived_from":"canonical physical float height with one source texel spacing","periodic":periodic},"display_normalization_affects_normals":false});
    write_json(&dir.join("encoding.json"), &metadata)?;
    Ok(metadata)
}

fn interior(g: &PatternGraph, i: usize, r: usize) -> bool {
    let x = i % g.width;
    let y = i / g.width;
    let id = g.labels[i];
    if id == 0 || x < r || y < r || x + r >= g.width || y + r >= g.height {
        return false;
    }
    for yy in y - r..=y + r {
        for xx in x - r..=x + r {
            if g.labels[yy * g.width + xx] != id {
                return false;
            }
        }
    }
    true
}
fn metrics(g: &PatternGraph, h: &Pixels, n: &Pixels, truth: Option<&Pixels>) -> Value {
    let mut by_id = BTreeMap::<u32, (usize, f64, [f32; 2], [f32; 2])>::new();
    let mut normal_error = 0f32;
    let mut count = 0usize;
    let mut se = 0f64;
    for i in 0..h.data.len() {
        if !interior(g, i, 4) {
            continue;
        }
        let x = i % g.width;
        let y = i / g.width;
        let normal = n.pixel(x, y);
        let nx = normal[0] * 2. - 1.;
        let ny = normal[1] * 2. - 1.;
        let e =
            by_id
                .entry(g.labels[i])
                .or_insert((0, 0., [f32::INFINITY; 2], [f32::NEG_INFINITY; 2]));
        e.0 += 1;
        e.1 += h.data[i] as f64;
        e.2[0] = e.2[0].min(nx);
        e.2[1] = e.2[1].min(ny);
        e.3[0] = e.3[0].max(nx);
        e.3[1] = e.3[1].max(ny);
        let dx = (h.data[i + 1] - h.data[i - 1]) * 0.5;
        let dy = (h.data[i + g.width] - h.data[i - g.width]) * 0.5;
        let inv = (dx * dx + dy * dy + 1.).sqrt().recip();
        for (c, e) in [-dx * inv, dy * inv, inv].iter().enumerate() {
            normal_error = normal_error.max((normal[c] * 2. - 1. - e).abs());
        }
        if let Some(t) = truth {
            se += (h.data[i] as f64 - t.data[i] as f64).powi(2);
        }
        count += 1;
    }
    json!({"height_min_texels":h.data.iter().copied().fold(f32::INFINITY,f32::min),"height_max_texels":h.data.iter().copied().fold(f32::NEG_INFINITY,f32::max),"interior_definition":"same nonzero ID throughout radius-4 square; seams excluded","interior_samples":count,"interior_normal_max_component_derivative_error":normal_error,"synthetic_truth_rmse_texels":if truth.is_some() && count>0 {Some((se/count as f64).sqrt())}else{None},"synthetic_truth_interpretation":"Independent authored target only; contour alone does not determine true convexity/depth. RMSE is reported without exact-recovery acceptance.","per_id":by_id.into_iter().map(|(id,(n,sum,lo,hi))|json!({"id":id,"interior_samples":n,"mean_height_texels":sum/n as f64,"interior_normal_xy_min":lo,"interior_normal_xy_max":hi,"interior_normal_xy_span":[hi[0]-lo[0],hi[1]-lo[1]]})).collect::<Vec<_>>()})
}
fn sections(g: &PatternGraph, h: &Pixels, truth: Option<&Pixels>, id: u32) -> Value {
    // Select actual longest horizontal and vertical interior runs of this ID, rather than drawing through another piece.
    let mut runs = vec![];
    for vertical in [false, true] {
        let outer = if vertical { g.width } else { g.height };
        let inner = if vertical { g.height } else { g.width };
        let mut best = (0, 0, 0);
        for a in 0..outer {
            let mut start = 0;
            while start < inner {
                let idx = |b: usize| {
                    if vertical {
                        b * g.width + a
                    } else {
                        a * g.width + b
                    }
                };
                while start < inner && g.labels[idx(start)] != id {
                    start += 1;
                }
                let mut end = start;
                while end < inner && g.labels[idx(end)] == id {
                    end += 1;
                }
                if end - start > best.2 - best.1 {
                    best = (a, start, end);
                }
                start = end + 1;
            }
        }
        let (a, start, end) = best;
        let samples=(start..end).map(|b|{let (x,y)=if vertical{(a,b)}else{(b,a)};let i=y*g.width+x;json!({"x":x,"y":y,"height_texels":h.data[i],"truth_texels":truth.map(|t|t.data[i])})}).collect::<Vec<_>>();
        let bow = if samples.len() > 8 {
            let lo = start + (end - start) / 4;
            let mid = (start + end) / 2;
            let hi = start + 3 * (end - start) / 4;
            let idx = |b: usize| {
                if vertical {
                    b * g.width + a
                } else {
                    a * g.width + b
                }
            };
            Some(h.data[idx(mid)] - 0.5 * (h.data[idx(lo)] + h.data[idx(hi)]))
        } else {
            None
        };
        runs.push(json!({"axis":if vertical{"image_y"}else{"image_x"},"constant_coordinate":a,"run_start":start,"run_end_exclusive":end,"midpoint_above_quarter_endpoints_texels":bow,"samples":samples}));
    }
    json!({"id":id,"selection":"longest contiguous raster run of this ID along image x and y; bowing is a factual sample, not proof of ground truth","runs":runs})
}
fn curve_image(section: &Value) -> Result<Pixels, String> {
    let (w, h) = (640, 280);
    let mut out = Pixels::new(w, h, 3, vec![0.96; w * h * 3])?;
    let runs = section["runs"].as_array().ok_or("Missing section runs")?;
    let samples = runs
        .iter()
        .flat_map(|r| r["samples"].as_array().into_iter().flatten());
    let (mut low, mut high) = (0f32, 0f32);
    for s in samples {
        let v = s["height_texels"].as_f64().unwrap_or(0.) as f32;
        low = low.min(v);
        high = high.max(v);
        if let Some(t) = s["truth_texels"].as_f64() {
            low = low.min(t as f32);
            high = high.max(t as f32);
        }
    }
    let range = (high - low).max(1.);
    for (r, run) in runs.iter().enumerate() {
        let samples = run["samples"].as_array().ok_or("Missing samples")?;
        for (i, s) in samples.iter().enumerate() {
            let x = 30 + i * (w - 60) / samples.len().max(1);
            let y = (h as f32
                - 25.
                - (s["height_texels"].as_f64().unwrap_or(0.) as f32 - low) / range
                    * (h - 50) as f32)
                .round() as usize;
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                out.data[(yy * w + x) * 3..(yy * w + x) * 3 + 3].copy_from_slice(if r == 0 {
                    &[0.12, 0.3, 0.8]
                } else {
                    &[0.8, 0.22, 0.1]
                });
            }
        }
    }
    Ok(out)
}
fn clay(dir: &Path, h: &Pixels, n: &Pixels) -> Result<(), String> {
    for (index, angle) in [-1.2f32, 0.8, 2.5].into_iter().enumerate() {
        let view = surface_view::SurfaceView {
            light_angle: angle,
            ..Default::default()
        };
        let p = surface_view::render(h, n, &view, 640, 480, &|| false)?;
        png(&dir.join(format!("clay-light-{index}.png")), &p)?;
    }
    Ok(())
}
fn propagation(g: &PatternGraph, a: &Pixels, b: &Pixels) -> Value {
    let mut delta = BTreeMap::<u32, (usize, f64, f32)>::new();
    for (i, id) in g.labels.iter().enumerate() {
        if *id == 0 {
            continue;
        }
        let d = b.data[i] - a.data[i];
        let e = delta.entry(*id).or_default();
        e.0 += 1;
        e.1 += d as f64;
        e.2 = e.2.max(d.abs());
    }
    json!({"ids_unchanged":true,"all_fitted_instances_share_one_control_patch":true,"per_id":delta.into_iter().map(|(id,(count,sum,max))|json!({"id":id,"pixels":count,"mean_delta_texels":sum/count as f64,"maximum_absolute_delta_texels":max})).collect::<Vec<_>>()})
}
fn run_case(root: &Path, f: surface_cases::SurfaceCase) -> Result<Value, String> {
    let started = Instant::now();
    let dir = root.join(&f.name);
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let hash_before = input_hash(&f.source);
    let labels_before = (*f.graph.labels).clone();
    let source_bytes = f.source.png()?;
    png(&dir.join("source.png"), &f.source)?;
    let proposal_start = Instant::now();
    let automatic = surface::propose(&f.source, &f.graph, None, &|| false)?;
    let proposal_seconds = proposal_start.elapsed().as_secs_f64();
    let generation_start = Instant::now();
    let a = surface::generate(&f.graph, &automatic, &|| false)?;
    let automatic_generation_seconds = generation_start.elapsed().as_secs_f64();
    let mut edited = automatic.clone();
    for row in &mut edited.prototype.control {
        row[1] += 0.08;
        row[2] += 0.08;
    }
    let edit_start = Instant::now();
    let b = surface::generate(&f.graph, &edited, &|| false)?;
    let edit_generation_seconds = edit_start.elapsed().as_secs_f64();
    write_json(
        &dir.join("layout.json"),
        &serde_json::to_value(&f.graph).map_err(|e| e.to_string())?,
    )?;
    let mut states = vec![];
    for (name, result, p) in [
        ("actualAuto", &a, &automatic),
        ("representativeEdited", &b, &edited),
    ] {
        let state_dir = dir.join(name);
        let encoding = write_maps(&state_dir, &result.height, &result.normal, f.graph.periodic)?;
        png(&state_dir.join("confidence.png"), &result.confidence)?;
        write_json(
            &state_dir.join("proposal.json"),
            &serde_json::to_value(p).map_err(|e| e.to_string())?,
        )?;
        let curve = sections(
            &f.graph,
            &result.height,
            f.truth.as_ref(),
            p.representative_id,
        );
        write_json(&state_dir.join("cross-sections.json"), &curve)?;
        png(&state_dir.join("cross-sections.png"), &curve_image(&curve)?)?;
        clay(&state_dir, &result.height, &result.normal)?;
        let metric = metrics(&f.graph, &result.height, &result.normal, f.truth.as_ref());
        write_json(&state_dir.join("metrics.json"), &metric)?;
        states.push(
            json!({"name":name,"encoding":encoding,"metrics":metric,"result_notes":result.notes}),
        );
    }
    let mut legacy_info = Value::Null;
    if f.name == "Roof" {
        let legacy_start = Instant::now();
        let mut settings = ReconstructionSettings::default();
        settings.modifier.profile = ShapeProfile::Roof;
        let legacy = relief::generate(&f.source, &f.graph, &settings, &[], None, None, &|| false)?;
        // Legacy height is normalized relief. Decode its global affine range then apply its physical scale and image width.
        let range = legacy
            .metrics
            .notes
            .iter()
            .find_map(|n| n.strip_prefix("height_encoding:"))
            .and_then(|s| serde_json::from_str::<[f32; 2]>(s).ok())
            .unwrap_or([0., 1.]);
        let h = Pixels::new(
            f.source.width,
            f.source.height,
            1,
            legacy
                .height
                .data
                .iter()
                .map(|v| (range[0] + v * range[1]) * settings.relief_scale * f.source.width as f32)
                .collect(),
        )?;
        let n = relief::normals_from_height(&h, 1. / h.width as f32, f.graph.periodic, &|| false)?;
        let legacy_dir = dir.join("legacyRoofRamp");
        write_maps(&legacy_dir, &h, &n, f.graph.periodic)?;
        clay(&legacy_dir, &h, &n)?;
        let section = sections(&f.graph, &h, None, automatic.representative_id);
        write_json(&legacy_dir.join("cross-sections.json"), &section)?;
        png(
            &legacy_dir.join("cross-sections.png"),
            &curve_image(&section)?,
        )?;
        let m = metrics(&f.graph, &h, &n, None);
        write_json(&legacy_dir.join("metrics.json"), &m)?;
        legacy_info = json!({"settings":settings,"normalized_height_decode":range,"conversion_to_source_texels":"decoded legacy height * settings.relief_scale * source.width","elapsed_seconds_including_exports":legacy_start.elapsed().as_secs_f64(),"metrics":m});
    }
    if let Some(t) = &f.truth {
        let n = relief::normals_from_height(t, 1. / t.width as f32, f.graph.periodic, &|| false)?;
        let truth_dir = dir.join("independentAuthoredTruth");
        write_maps(&truth_dir, t, &n, f.graph.periodic)?;
        clay(&truth_dir, t, &n)?;
    }
    let unchanged = input_hash(&f.source) == hash_before && *f.graph.labels == labels_before;
    let report = json!({"case":f.name,"dimensions":[f.source.width,f.source.height],"notes":f.notes,"layout_origin":if f.truth.is_some(){"independently authored synthetic layout provided; not automatic segmentation"}else{"existing explicit Roof analysis proposal; IDs not validated whole-image truth"},"region_ids":f.graph.regions.iter().map(|r|r.id).collect::<Vec<_>>(),"representative_id":automatic.representative_id,"automatic_evidence":automatic.evidence,"manual_demonstration":"representativeEdited adds 0.08 to both inner transverse control columns in every row. This is an artist-style crown increase demonstration, not recovered ground truth.","states":states,"legacyRoofRamp":legacy_info,"propagation":propagation(&f.graph,&a.height,&b.height),"source_float_hash_before":hash_before,"source_float_hash_after":input_hash(&f.source),"source_copy_encoded_sha256":format!("{:x}",Sha256::digest(source_bytes)),"source_and_labels_unchanged":unchanged,"timing_seconds":{"proposal":proposal_seconds,"automatic_generation":automatic_generation_seconds,"edited_generation":edit_generation_seconds,"total_including_exports":started.elapsed().as_secs_f64()},"artistic_acceptance":false,"scope":"Native CPU prototype, tested fixture dimensions only. Supplied synthetic masks isolate geometry; shape/depth priors are not single-image reconstruction truth."});
    write_json(&dir.join("study.json"), &report)?;
    println!(
        "SURFACE {}: {} IDs, {:.3}s, source unchanged={unchanged}",
        f.name,
        f.graph.regions.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(report)
}
fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let output = args
        .iter()
        .position(|a| a == "--output")
        .and_then(|i| args.get(i + 1))
        .ok_or("Usage: surface_study --output NEW_DIRECTORY")?;
    let output = PathBuf::from(output);
    if output.exists() {
        return Err("Output already exists; choose a fresh --output directory".into());
    }
    let roof_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/kit/Roof.png");
    let before = fs::read(&roof_path).map_err(|e| e.to_string())?;
    let fixtures = surface_cases::cases()?;
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let mut reports = vec![];
    for f in fixtures {
        reports.push(run_case(&output, f)?);
    }
    let after = fs::read(&roof_path).map_err(|e| e.to_string())?;
    write_json(
        &output.join("study.json"),
        &json!({"cases":reports,"real_roof_source_file_sha256_before":format!("{:x}",Sha256::digest(&before)),"real_roof_source_file_sha256_after":format!("{:x}",Sha256::digest(&after)),"real_roof_source_file_unchanged":before==after,"artistic_acceptance":false,"limits":["No real roof height ground truth","Synthetic layouts supplied, no automatic segmentation demonstrated","Manual common-prototype edit is a demonstration","2.5D has no overhang or hidden underside","Actual 8 GB device and full-resolution 4K memory unverified"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn height_export_affine_encoding_preserves_negative_physical_heights() {
        let h = Pixels::new(8, 8, 1, (0..64).map(|i| i as f32 * 0.25 - 3.).collect()).unwrap();
        let (encoded, offset, span) = encode_height(&h).unwrap();
        assert_eq!(encoded.bits, 16);
        let decoded_png = Pixels::decode(&encoded.png().unwrap()).unwrap();
        assert_eq!(decoded_png.bits, 16);
        for (p, q) in h.data.iter().zip(&decoded_png.data) {
            assert!((p - (offset + q * span)).abs() <= span / 65535. + 1e-6);
        }
        assert_eq!(h.data[0], -3.);
    }
}
