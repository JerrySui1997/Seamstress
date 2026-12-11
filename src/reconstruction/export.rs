//! Portable PNG persistence and transactional directory export, without source mutation.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

pub const ALGORITHM: &str = "native-piece-relief-v1";
fn require_new_directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err("Export directory already exists; choose a new destination".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
fn maps(bundle: &MaterialBundle) -> [(&str, &Pixels); 7] {
    [
        ("colour", &bundle.colour),
        ("height", &bundle.height),
        ("normal", &bundle.normal),
        ("lines", &bundle.lines),
        ("ink", &bundle.ink),
        ("repair_mask", &bundle.repair_mask),
        ("confidence", &bundle.confidence),
    ]
}
fn validate_bundle(bundle: &MaterialBundle) -> Result<(), String> {
    for (name, p) in maps(bundle) {
        super::relief::validate_image(p, None)?;
        if (p.width, p.height) != (bundle.colour.width, bundle.colour.height) {
            return Err(format!("{name} dimensions differ from colour"));
        }
        if p.data.iter().any(|v| !(0. ..=1.).contains(v)) {
            return Err(format!(
                "{name} must contain normalized samples; export would clip"
            ));
        }
    }
    if bundle.height.channels != 1
        || bundle.normal.channels != 3
        || bundle.lines.channels != 1
        || bundle.ink.channels != 4
        || bundle.repair_mask.channels != 1
        || bundle.confidence.channels != 1
    {
        return Err("Invalid material map channels".into());
    }
    super::relief::validate_graph(&bundle.colour, &bundle.graph)?;
    for (name, p) in &bundle.feature_masks {
        if !valid_feature_name(name) {
            return Err("Invalid feature filename".into());
        }
        super::relief::validate_image(p, Some(1))?;
        if (p.width, p.height) != (bundle.colour.width, bundle.colour.height)
            || p.data.iter().any(|v| !(0. ..=1.).contains(v))
        {
            return Err("Invalid feature mask".into());
        }
    }
    Ok(())
}
fn valid_feature_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn png(p: &Pixels, height: bool) -> Result<Vec<u8>, String> {
    if height {
        let mut p = p.clone();
        p.bits = 16;
        p.png()
    } else {
        p.png()
    }
}
fn asset(name: &str, bytes: Vec<u8>) -> Arc<crate::document::SourceAsset> {
    Arc::new(crate::document::SourceAsset {
        name: format!("{name}.png"),
        original_path: None,
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        encoded_base64: STANDARD.encode(bytes),
    })
}
pub fn store(bundle: &MaterialBundle, settings_hash: &str) -> Result<StoredBundle, String> {
    store_cancellable(bundle, settings_hash, &|| false)
}
pub fn store_cancellable(
    bundle: &MaterialBundle,
    settings_hash: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<StoredBundle, String> {
    cancelled(cancel)?;
    validate_bundle(bundle)?;
    let mut assets = BTreeMap::new();
    for (name, p) in maps(bundle) {
        cancelled(cancel)?;
        let bytes = png(p, name == "height")?;
        cancelled(cancel)?;
        assets.insert(name.into(), asset(name, bytes));
    }
    for (name, p) in &bundle.feature_masks {
        let name = format!("feature_{name}");
        cancelled(cancel)?;
        let bytes = png(p, false)?;
        cancelled(cancel)?;
        assets.insert(name.clone(), asset(&name, bytes));
    }
    Ok(StoredBundle {
        maps: assets,
        settings_hash: settings_hash.into(),
        algorithm: ALGORITHM.into(),
        metrics: bundle.metrics.clone(),
    })
}

struct Stage {
    path: PathBuf,
    armed: bool,
}
impl Drop for Stage {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
fn make_stage(parent: &Path) -> Result<Stage, String> {
    for _ in 0..8 {
        let mut random = [0u8; 12];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        let suffix = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let path = parent.join(format!(".seamstress-export-{suffix}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(Stage { path, armed: true }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Cannot create unique export staging directory".into())
}
fn write_map(
    directory: &Path,
    name: &str,
    p: &Pixels,
    flip_y: bool,
    gutter: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    cancelled(cancel)?;
    let mut out = p.wrap_gutter(gutter)?;
    if name == "normal" && flip_y {
        for row in out.data.chunks_exact_mut(out.width * 3) {
            cancelled(cancel)?;
            for v in row.chunks_exact_mut(3) {
                v[1] = 1. - v[1];
            }
        }
    }
    if name == "height" {
        out.bits = 16;
    }
    let bytes = out.png()?;
    cancelled(cancel)?;
    fs::write(directory.join(format!("{name}.png")), bytes).map_err(|e| e.to_string())
}

/// Encoding is a single global affine transform; physical displacement is
/// `(height * range + offset) * relief_scale`, with zero-offset normals.
pub fn height_encoding(bundle: &MaterialBundle) -> (f32, f32) {
    bundle
        .metrics
        .notes
        .iter()
        .find_map(|note| note.strip_prefix("height_encoding:"))
        .and_then(|s| serde_json::from_str::<[f32; 2]>(s).ok())
        .map(|a| (a[0], a[1]))
        .unwrap_or((0., 1.))
}
pub fn export_bundle(
    directory: &Path,
    branch: &ReconstructionBranch,
    bundle: &MaterialBundle,
    flip_y: bool,
    gutter: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    cancelled(cancel)?;
    validate_bundle(bundle)?;
    require_new_directory(directory)?;
    let name = directory
        .file_name()
        .ok_or("Export must name a new directory")?;
    if name == "." || name == ".." {
        return Err("Invalid export directory name".into());
    }
    let parent = directory
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).map_err(|e| e.to_string())?;
    if !parent.is_dir() {
        return Err("Export parent must be a directory".into());
    }
    let destination = parent.join(name);
    let (w, h) = (bundle.colour.width, bundle.colour.height);
    if gutter > w.min(h)
        || gutter
            .checked_mul(2)
            .and_then(|v| w.checked_add(v))
            .zip(gutter.checked_mul(2).and_then(|v| h.checked_add(v)))
            .is_none_or(|(w, h)| w.checked_mul(h).is_none_or(|n| n > 40_000_000))
    {
        return Err("Invalid wrap gutter footprint".into());
    }
    let mut stage = make_stage(&parent)?;
    for (name, p) in maps(bundle) {
        write_map(&stage.path, name, p, flip_y, gutter, cancel)?;
    }
    // Persist retained planes directly, otherwise derive only one family at a time.
    for family in [
        "boundaries",
        "height",
        "normal",
        "convex",
        "concave",
        "painted",
    ] {
        cancelled(cancel)?;
        if let Some(p) = bundle.feature_masks.get(family) {
            write_map(
                &stage.path,
                &format!("feature_{family}"),
                p,
                false,
                gutter,
                cancel,
            )?;
            continue;
        }
        let normal_only = bundle
            .metrics
            .notes
            .iter()
            .any(|n| n == "Lines use imported normals; relief uses region geometry");
        let feature = super::lines::feature(
            &bundle.colour,
            if normal_only {
                None
            } else {
                Some(&bundle.height)
            },
            Some(&bundle.normal),
            &bundle.graph,
            &branch.settings.lines,
            &branch.settings.modifier,
            family,
            cancel,
        )?;
        write_map(
            &stage.path,
            &format!("feature_{family}"),
            &feature,
            false,
            gutter,
            cancel,
        )?;
    }
    let (ow, oh) = (w + 2 * gutter, h + 2 * gutter);
    let mut labels =
        BufWriter::new(fs::File::create(stage.path.join("labels.bin")).map_err(|e| e.to_string())?);
    let mut preview = vec![0.; ow * oh * 3];
    for y in 0..oh {
        cancelled(cancel)?;
        for x in 0..ow {
            let sx = (x + w - gutter) % w;
            let sy = (y + h - gutter) % h;
            let id = bundle.graph.labels[sy * w + sx];
            labels
                .write_all(&id.to_le_bytes())
                .map_err(|e| e.to_string())?;
            let hash = id.wrapping_mul(0x9e3779b9);
            let i = (y * ow + x) * 3;
            if id != 0 {
                preview[i] = 0.2 + ((hash >> 16) & 255) as f32 / 425.;
                preview[i + 1] = 0.2 + ((hash >> 8) & 255) as f32 / 425.;
                preview[i + 2] = 0.2 + (hash & 255) as f32 / 425.;
            }
        }
    }
    labels.flush().map_err(|e| e.to_string())?;
    drop(labels);
    write_map(
        &stage.path,
        "ids",
        &Pixels::new(ow, oh, 3, preview)?,
        false,
        0,
        cancel,
    )?;
    let (offset, range) = height_encoding(bundle);
    let graph = &bundle.graph;
    // Large categorical/confidence arrays live in binary/PNG, never expanded into
    // millions of serde_json::Value objects in the metadata working set.
    let metadata = serde_json::json!({"algorithm":ALGORITHM,"input_hash":branch.input_hash,"stack_hash":branch.stack_hash,"settings_hash":super::settings_hash(branch),"settings":branch.settings,"repairs":branch.repairs,"graph":{"width":graph.width,"height":graph.height,"family":graph.family,"periodic":graph.periodic,"regions":graph.regions,"groups":graph.groups,"adjacency":graph.adjacency,"overlaps":graph.overlaps,"next_id":graph.next_id,"labels_file":"labels.bin","confidence_file":"confidence.png"},"evidence":bundle.graph.evidence,"metrics":bundle.metrics,"height":{"encoding":"normalized_grayscale16","offset":offset,"range":range,"relief_scale":branch.settings.relief_scale,"effective_relief_scale":branch.settings.relief_scale*range,"physical_width":1.0,"physical_height":h as f64/w as f64},"normal":{"encoding":"tangent_rgb8","y":if flip_y{"negative"}else{"positive"},"derived_from":"height"},"labels":{"file":"labels.bin","width":ow,"height":oh,"format":"uint32_little_endian","sampling":"nearest_categorical","gutter":gutter},"source_dimensions":[w,h]});
    fs::write(
        stage.path.join("metadata.json"),
        serde_json::to_vec_pretty(&metadata).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    cancelled(cancel)?;
    require_new_directory(&destination)?;
    fs::rename(&stage.path, &destination).map_err(|e| e.to_string())?;
    stage.armed = false;
    Ok(())
}
