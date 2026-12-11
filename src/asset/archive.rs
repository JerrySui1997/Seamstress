//! Portable version-4 through version-10 projects. Entries are never extracted.
use crate::document::Document;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BLOB_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_VERSION: u32 = 10;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    document: Value,
    mesh_blob: String,
    resources: BTreeMap<String, String>,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn project_version(project: &super::AssetProject) -> u32 {
    if project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .any(|layer| {
            matches!(
                layer.operation,
                super::MaterialOperation::Paint { base: Some(_), .. }
            )
        })
    {
        return 10;
    }
    if super::mesh_maps::uses_project(project)
        || super::mesh_generators::uses_project(project)
        || super::object_projection::uses_project(project)
    {
        return 9;
    }
    if project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .any(|layer| !layer.channel_mixing.is_empty() || layer.blend as u8 >= 5)
    {
        return 8;
    }
    if project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .any(|layer| !layer.effects.is_empty() || !layer.mask.effects.is_empty())
    {
        return 7;
    }
    let strokes = || {
        project
            .texture_sets
            .iter()
            .flat_map(|set| &set.layers)
            .flat_map(|layer| {
                let painted = match &layer.operation {
                    super::MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
                    _ => &[],
                };
                layer.mask.strokes.iter().chain(painted)
            })
    };
    if project.mesh.source_topology.is_some() || strokes().any(|stroke| stroke.protection.is_some())
    {
        6
    } else if strokes().any(|stroke| stroke.evaluator_version == 2)
        || !project.resource_sources.is_empty()
    {
        5
    } else {
        4
    }
}

pub fn encode(document: &Document) -> Result<Vec<u8>, String> {
    encode_in_context(document, super::mesh_generators::InputContext::Authored)
}
pub(crate) fn encode_preset_template(document: &Document) -> Result<Vec<u8>, String> {
    encode_in_context(
        document,
        super::mesh_generators::InputContext::PresetTemplate,
    )
}
fn encode_in_context(
    document: &Document,
    context: super::mesh_generators::InputContext,
) -> Result<Vec<u8>, String> {
    document.validate_with_work_in_context(
        &|| false,
        &Default::default(),
        &Default::default(),
        context,
    )?;
    let project = document
        .asset
        .as_ref()
        .ok_or("Choose JSON saving for a tile project")?;
    project.mesh.verify_identity()?;
    let mesh = serde_json::to_vec(project.mesh.as_ref()).map_err(|e| e.to_string())?;
    if mesh.len() as u64 > MAX_BLOB_BYTES {
        return Err("Mesh archive entry exceeds limit".into());
    }
    let mesh_hash = hash(&mesh);
    let mut blobs = BTreeMap::from([(mesh_hash.clone(), mesh.as_slice())]);
    let mut resources = BTreeMap::new();
    for (key, resource) in &project.resources {
        if resource.bytes.len() as u64 > MAX_BLOB_BYTES
            || key != &resource.sha256
            || hash(&resource.bytes) != *key
        {
            return Err("Resource checksum or size is invalid".into());
        }
        resources.insert(key.clone(), key.clone());
        blobs.insert(key.clone(), resource.bytes.as_slice());
    }
    let mut document = serde_json::to_value(document).map_err(|e| e.to_string())?;
    document["asset"]["mesh"] = Value::Null;
    let manifest = serde_json::to_vec(&Manifest {
        format: "texture-workshop".into(),
        version: project_version(project),
        document,
        mesh_blob: mesh_hash,
        resources,
    })
    .map_err(|e| e.to_string())?;
    if manifest.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("Project manifest exceeds 64 MiB".into());
    }
    let total = blobs
        .values()
        .try_fold(manifest.len() as u64, |sum, bytes| {
            sum.checked_add(bytes.len() as u64)
                .ok_or("Archive size overflow")
        })?;
    if total > MAX_ARCHIVE_BYTES {
        return Err("Project exceeds 2 GiB archive budget".into());
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("manifest.json", options)
        .map_err(|e| e.to_string())?;
    zip.write_all(&manifest).map_err(|e| e.to_string())?;
    for (key, bytes) in blobs {
        zip.start_file(format!("assets/{key}"), options)
            .map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

pub fn decode(bytes: &[u8]) -> Result<Document, String> {
    decode_cancellable(bytes, &|| false)
}
pub(crate) fn decode_cancellable(
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
) -> Result<Document, String> {
    decode_controlled(
        bytes,
        cancel,
        &super::stabilization::control::Counters::default(),
    )
}
pub(crate) fn decode_controlled(
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
    counters: &super::stabilization::control::Counters,
) -> Result<Document, String> {
    decode_with_capacity(bytes, cancel, counters, &Default::default()).map(|(document, _)| document)
}
pub(crate) fn decode_with_capacity(
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
    counters: &super::stabilization::control::Counters,
    budget: &super::stabilization::control::ScratchBudget,
) -> Result<(Document, super::stabilization::control::ScratchPermit), String> {
    decode_with_capacity_in_context(
        bytes,
        cancel,
        counters,
        budget,
        super::mesh_generators::InputContext::Authored,
    )
}
pub(crate) fn decode_preset_template(
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
) -> Result<Document, String> {
    decode_with_capacity_in_context(
        bytes,
        cancel,
        &Default::default(),
        &Default::default(),
        super::mesh_generators::InputContext::PresetTemplate,
    )
    .map(|(document, _)| document)
}
fn decode_with_capacity_in_context(
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
    counters: &super::stabilization::control::Counters,
    budget: &super::stabilization::control::ScratchBudget,
    context: super::mesh_generators::InputContext,
) -> Result<(Document, super::stabilization::control::ScratchPermit), String> {
    if cancel() {
        return Err("Project preparation cancelled".into());
    }
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err("Archive exceeds 2 GiB".into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if zip.len() > 4098 {
        return Err("Archive contains too many entries".into());
    }
    let mut total = 0u64;
    let mut names = std::collections::HashSet::new();
    for i in 0..zip.len() {
        if cancel() {
            return Err("Project preparation cancelled".into());
        }
        let file = zip.by_index(i).map_err(|e| e.to_string())?;
        if !names.insert(file.name().to_string()) {
            return Err("Archive contains duplicate entries".into());
        }
        total = total
            .checked_add(file.size())
            .ok_or("Archive size overflow")?;
        if total > MAX_ARCHIVE_BYTES || file.size() > MAX_BLOB_BYTES {
            return Err("Expanded archive exceeds resource budget".into());
        }
        if file.name() != "manifest.json"
            && !file.name().strip_prefix("assets/").is_some_and(valid_hash)
        {
            return Err("Invalid archive entry name".into());
        }
    }
    let manifest = read_entry(&mut zip, "manifest.json", MAX_MANIFEST_BYTES, cancel)?;
    let (manifest, manifest_capacity, mut typed_capacity) =
        super::stabilization::control::json::archive_manifest(&manifest, budget, cancel)?;
    let mut manifest: Manifest = serde_json::from_value(manifest).map_err(|e| e.to_string())?;
    if manifest.format != "texture-workshop" || !(4..=MAX_VERSION).contains(&manifest.version) {
        return Err("Unsupported asset archive format".into());
    }
    let mesh = read_blob(&mut zip, &manifest.mesh_blob, cancel)?;
    let asset = manifest
        .document
        .as_object_mut()
        .ok_or("Archive document must be an object")?
        .get_mut("asset")
        .and_then(Value::as_object_mut)
        .ok_or("Archive asset must be an object")?;
    asset.insert(
        "mesh".into(),
        serde_json::from_slice(&mesh).map_err(|e| e.to_string())?,
    );
    let mut document: Document =
        serde_json::from_value(manifest.document).map_err(|e| e.to_string())?;
    let project = Arc::make_mut(
        document
            .asset
            .as_mut()
            .ok_or("Archive is missing asset content")?,
    );
    project.mesh.verify_identity()?;
    if manifest.version < 10 && project_version(project) == 10 {
        return Err("Converted Paint layers require archive version 10".into());
    }
    if manifest.version < 9 && project_version(project) == 9 {
        return Err(
            "Object projections, mesh maps or mesh generators require archive version 9".into(),
        );
    }
    if manifest.version < 8 && project_version(project) == 8 {
        return Err("Per-channel or extended blending requires archive version 8".into());
    }
    if manifest.version < 7 && project_version(project) == 7 {
        return Err("Mask/content effects require archive version 7".into());
    }
    if manifest.version < 6 && project_version(project) == 6 {
        return Err(
            "Paint protection or source polygon topology requires archive version 6".into(),
        );
    }
    if manifest.version == 4 && project_version(project) > 4 {
        return Err(
            "Evaluator version 2 or tracked image sources require archive version 5".into(),
        );
    }
    if manifest.resources.len() != project.resources.len() {
        return Err("Archive resource index does not match the project".into());
    }
    for (key, resource) in &mut project.resources {
        if manifest.resources.get(key) != Some(key) || resource.sha256 != *key {
            return Err("Invalid resource identity".into());
        }
        Arc::make_mut(resource).bytes = Arc::new(read_blob(&mut zip, key, cancel)?);
    }
    let mut typed_bytes = 0usize;
    for layer in project.texture_sets.iter().flat_map(|set| &set.layers) {
        let painted = match &layer.operation {
            super::MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
            _ => &[],
        };
        for stroke in painted.iter().chain(&layer.mask.strokes) {
            if cancel() {
                return Err("Archive preparation cancelled".into());
            }
            let bytes = match &stroke.path {
                super::StrokePath::UvStabilized(path) => {
                    path.input.capacity() * std::mem::size_of::<super::stabilization::InputPoint>()
                        + path.dabs.capacity() * std::mem::size_of::<super::stabilization::UvDab>()
                }
                super::StrokePath::SurfaceStabilized(path) => {
                    path.input.capacity() * std::mem::size_of::<super::stabilization::InputPoint>()
                        + path.dabs.capacity()
                            * std::mem::size_of::<super::stabilization::SurfaceDab>()
                        + path.mesh_hash.capacity()
                }
                _ => 0,
            };
            typed_bytes = typed_bytes
                .checked_add(bytes)
                .ok_or("Archive preparation capacity overflow")?;
        }
    }
    typed_capacity.resize(typed_bytes)?;
    drop(manifest_capacity);
    document.validate_with_work_in_context(cancel, counters, budget, context)?;
    Ok((document, typed_capacity))
}

fn valid_hash(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
fn read_blob(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    key: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    if !valid_hash(key) {
        return Err("Invalid archive checksum key".into());
    }
    let bytes = read_entry(zip, &format!("assets/{key}"), MAX_BLOB_BYTES, cancel)?;
    if hash_cancellable(&bytes, cancel)? != key {
        return Err("Archive resource checksum mismatch".into());
    }
    Ok(bytes)
}
fn read_entry(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let entry = zip
        .by_name(name)
        .map_err(|e| format!("Missing archive entry {name}: {e}"))?;
    if entry.size() > limit {
        return Err("Archive entry exceeds decoded limit".into());
    }
    let bytes = read_controlled(entry, limit, cancel)?;
    Ok(bytes)
}

pub fn load(path: &Path) -> Result<Document, String> {
    load_with_hash(path).map(|(document, _)| document)
}

/// The ownership baseline describes exactly the bytes accepted by the decoder.
pub(crate) fn load_with_hash(path: &Path) -> Result<(Document, String), String> {
    load_with_hash_cancellable(path, &|| false)
}
pub(crate) fn load_with_hash_cancellable(
    path: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<(Document, String), String> {
    load_with_hash_controlled(
        path,
        cancel,
        &super::stabilization::control::Counters::default(),
    )
}
pub(crate) fn load_with_hash_controlled(
    path: &Path,
    cancel: &dyn Fn() -> bool,
    counters: &super::stabilization::control::Counters,
) -> Result<(Document, String), String> {
    let (document, hash, _capacity) =
        load_with_hash_capacity(path, cancel, counters, &Default::default())?;
    Ok((document, hash))
}
pub(crate) fn load_with_hash_prepared(
    path: &Path,
    cancel: &dyn Fn() -> bool,
    control: &mut super::stabilization::control::WorkControl,
) -> Result<(Document, String), String> {
    let (document, hash, capacity) =
        load_with_hash_capacity(path, cancel, &control.counters, &control.scratch)?;
    control.retain(capacity);
    Ok((document, hash))
}
fn load_with_hash_capacity(
    path: &Path,
    cancel: &dyn Fn() -> bool,
    counters: &super::stabilization::control::Counters,
    budget: &super::stabilization::control::ScratchBudget,
) -> Result<
    (
        Document,
        String,
        super::stabilization::control::ScratchPermit,
    ),
    String,
> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_ARCHIVE_BYTES {
        return Err("Project file exceeds resource budget".into());
    }
    let bytes = read_controlled(
        std::fs::File::open(path).map_err(|e| e.to_string())?,
        MAX_ARCHIVE_BYTES,
        cancel,
    )?;
    let (document, capacity) = if bytes.starts_with(b"PK") {
        decode_with_capacity(&bytes, cancel, counters, budget)?
    } else {
        (
            Document::from_json(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)?,
            budget.reserve(0)?,
        )
    };
    Ok((document, hash_cancellable(&bytes, cancel)?, capacity))
}
fn hash_cancellable(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<String, String> {
    let mut digest = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) {
        if cancel() {
            return Err("Project preparation cancelled".into());
        }
        digest.update(chunk);
    }
    Ok(format!("{:x}", digest.finalize()))
}
fn read_controlled(
    mut reader: impl Read,
    limit: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if cancel() {
            return Err("Project preparation cancelled".into());
        }
        let count = reader.read(&mut chunk).map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(bytes);
        }
        let required = bytes
            .len()
            .checked_add(count)
            .filter(|count| (*count as u64) <= limit)
            .ok_or("Expanded archive entry exceeds limit")?;
        if required > bytes.capacity() {
            let capacity = bytes
                .capacity()
                .max(64 * 1024)
                .checked_mul(2)
                .ok_or("Archive capacity overflow")?
                .max(required)
                .min(limit as usize);
            bytes
                .try_reserve_exact(capacity - bytes.len())
                .map_err(|_| "Archive storage allocation failed")?;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
}

pub fn save_new(path: &Path, document: &Document) -> Result<(), String> {
    let bytes = encode(document)?;
    write_atomic_new(path, &bytes)
}

pub fn publish_directory(
    destination: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if destination.exists() {
        return Err("Choose a fresh output directory".into());
    }
    let parent = destination
        .parent()
        .ok_or("Output needs a parent directory")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let temporary = parent.join(format!(".tw-output-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&temporary).map_err(|e| e.to_string())?;
    let result = write(&temporary).and_then(|_| {
        if destination.exists() {
            return Err("Output destination was created by another writer".into());
        }
        std::fs::rename(&temporary, destination).map_err(|e| e.to_string())
    });
    if result.is_err() && temporary.parent() == Some(parent.as_path()) {
        let _ = std::fs::remove_dir_all(temporary);
    }
    result
}

pub fn write_atomic_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let suffix = u64::from_le_bytes(random);
    let temporary = path.with_extension(format!("tw-saving-{suffix:x}"));
    // Only clean up a staging file after this invocation created it.
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        // Link creation publishes the completed file atomically and refuses an
        // existing destination, including one created concurrently.
        std::fs::hard_link(&temporary, path).map_err(|e| {
            format!("Choose a fresh destination on a filesystem supporting atomic publication: {e}")
        })
    })();
    if temporary.exists() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

/// The open handle provides process-wide exclusive ownership on Windows.
pub struct ProjectLease {
    _file: std::fs::File,
    pub path: PathBuf,
    pub saved_hash: String,
}
impl ProjectLease {
    pub fn acquire(path: &Path) -> Result<Self, String> {
        let mut lease = Self::acquire_for_load(path)?;
        lease.saved_hash = hash(&std::fs::read(&lease.path).map_err(|e| e.to_string())?);
        Ok(lease)
    }
    pub(crate) fn acquire_for_load(path: &Path) -> Result<Self, String> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let lock = path.with_extension("twproj.lock");
        let mut options = std::fs::OpenOptions::new();
        options.create(true).read(true).write(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options
            .open(lock)
            .map_err(|e| format!("Project is already owned or cannot be locked: {e}"))?;
        Ok(Self {
            _file: file,
            path,
            saved_hash: String::new(),
        })
    }

    pub fn save(&mut self, document: &Document) -> Result<(), String> {
        let bytes = encode(document)?;
        if hash(&std::fs::read(&self.path).map_err(|e| e.to_string())?) != self.saved_hash {
            return Err(
                "Project changed outside this session; reopen or save to a fresh filename".into(),
            );
        }
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        let temporary = self
            .path
            .with_extension(format!("tw-replace-{:x}", u64::from_le_bytes(random)));
        write_atomic_new(&temporary, &bytes)?;
        if let Err(error) = std::fs::rename(&temporary, &self.path) {
            let _ = std::fs::remove_file(temporary);
            return Err(error.to_string());
        }
        self.saved_hash = hash(&bytes);
        Ok(())
    }
}
