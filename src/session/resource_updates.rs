//! Shared resource-update orchestration. Authored image walking stays in asset::resources.
use crate::{
    asset::{
        AssetProject,
        resources::{self, ResourceSource},
    },
    document::Document,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn is_read(method: &str) -> bool {
    matches!(
        method,
        "asset.resource.list" | "asset.resource.uses" | "asset.resource.source.check"
    )
}

fn text<'a>(params: &'a Value, field: &str) -> Result<&'a str, String> {
    params[field]
        .as_str()
        .ok_or_else(|| format!("Missing {field}"))
}

fn project(document: &Document) -> Result<&AssetProject, String> {
    document
        .asset
        .as_deref()
        .ok_or_else(|| "Import a mesh first".into())
}

fn image(project: &AssetProject, key: &str) -> Result<(), String> {
    let resource = project.resources.get(key).ok_or("Unknown image resource")?;
    if resource.bytes.starts_with(crate::asset::sampling::MAGIC) {
        return Err("Captured material samples are immutable; choose an image resource".into());
    }
    Ok(())
}

fn tracked(project: &AssetProject, key: &str, id: &str) -> Result<ResourceSource, String> {
    image(project, key)?;
    project
        .resource_sources
        .get(key)
        .into_iter()
        .flatten()
        .find(|source| source.identity() == id)
        .cloned()
        .ok_or_else(|| "Unknown tracked image source; inspect sources again".into())
}

fn attach(project: &mut AssetProject, key: &str, source: ResourceSource) -> Result<bool, String> {
    let sources = project.resource_sources.entry(key.into()).or_default();
    if sources
        .iter()
        .any(|existing| existing.identity() == source.identity())
    {
        return Ok(false);
    }
    if sources.len() >= 16 {
        return Err("Image source limit reached (16); remove an unused source first".into());
    }
    sources.push(source);
    Ok(true)
}

/// File imports retain the existing workspace containment and library manifest checks.
fn import(
    root: &Path,
    source: &ResourceSource,
    cancel: &dyn Fn() -> bool,
) -> Result<crate::asset::Resource, String> {
    source.validate()?;
    let (method, params) = match source {
        ResourceSource::Workspace { path } => ("asset.image.import", json!({"path":path})),
        ResourceSource::Library { id, root } => {
            let mut params = json!({"id":id});
            if let Some(root) = root {
                params["root"] = json!(root);
            }
            ("library.import", params)
        }
    };
    super::commands::imported_resource(root, method, &params, cancel)
}

enum SourceFailure {
    Missing,
    Unavailable(String),
}

/// Walk relative components to classify a missing file without following an
/// existing parent outside the workspace. Final admission uses the shared rule.
fn workspace_path(root: &Path, relative: &str) -> Result<PathBuf, SourceFailure> {
    let root = root
        .canonicalize()
        .map_err(|e| SourceFailure::Unavailable(e.to_string()))?;
    let mut path = root.clone();
    for part in relative.split(['/', '\\']) {
        path.push(part);
        path = path.canonicalize().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                SourceFailure::Missing
            } else {
                SourceFailure::Unavailable(e.to_string())
            }
        })?;
        if !path.starts_with(&root) {
            return Err(SourceFailure::Unavailable(
                "Path escapes the active workspace".into(),
            ));
        }
    }
    crate::bridge::resolve_path(&root, relative, true).map_err(SourceFailure::Unavailable)
}

fn observed_hash(
    root: &Path,
    source: &ResourceSource,
    cancel: &dyn Fn() -> bool,
) -> Result<Result<String, SourceFailure>, String> {
    source.validate()?;
    if cancel() {
        return Err("Image source check cancelled".into());
    }
    let resolved = match source {
        ResourceSource::Workspace { path } => {
            workspace_path(root, path).map(|p| (p, None, 256 * 1024 * 1024u64))
        }
        ResourceSource::Library {
            id,
            root: library_root,
        } => {
            let mut params = json!({"id":id});
            if let Some(root) = library_root {
                params["root"] = json!(root);
            }
            crate::library::session_query(root, "get", &params)
                .map_err(SourceFailure::Unavailable)
                .and_then(|selected| {
                    let asset = &selected["asset"];
                    if asset["kind"] == "brush_preset" {
                        return Err(SourceFailure::Unavailable(
                            "Choose an image, not a brush preset".into(),
                        ));
                    }
                    let path = asset["file"].as_str().ok_or_else(|| {
                        SourceFailure::Unavailable("Library image has no file".into())
                    })?;
                    Ok((
                        PathBuf::from(path),
                        asset["metadata"]["alpha_sha256"]
                            .as_str()
                            .map(str::to_owned),
                        128 * 1024 * 1024u64,
                    ))
                })
        }
    };
    let (path, expected, limit) = match resolved {
        Ok(value) => value,
        Err(error) => return Ok(Err(error)),
    };
    let hash = (|| -> std::io::Result<String> {
        let mut file = std::fs::File::open(path)?;
        if file.metadata()?.len() > limit {
            return Err(std::io::Error::other(
                "Image source exceeds its input size limit",
            ));
        }
        let mut digest = Sha256::new();
        let mut bytes = 0u64;
        let mut chunk = [0u8; 64 * 1024];
        loop {
            if cancel() {
                return Err(std::io::Error::other("Image source check cancelled"));
            }
            let count = file.read(&mut chunk)?;
            if count == 0 {
                break;
            }
            bytes = bytes.saturating_add(count as u64);
            if bytes > limit {
                return Err(std::io::Error::other(
                    "Image source exceeds its input size limit",
                ));
            }
            digest.update(&chunk[..count]);
        }
        Ok(format!("{:x}", digest.finalize()))
    })();
    if cancel() {
        return Err("Image source check cancelled".into());
    }
    Ok(match hash {
        Ok(hash) if expected.as_ref().is_some_and(|expected| *expected != hash) => {
            Err(SourceFailure::Unavailable(
                "Library image checksum differs from its manifest; refresh the pack".into(),
            ))
        }
        Ok(hash) => Ok(hash),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(SourceFailure::Missing),
        Err(error) => Err(SourceFailure::Unavailable(error.to_string())),
    })
}

pub(super) fn read(
    document: &Document,
    method: &str,
    params: &Value,
    root: &Path,
    revision: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let project = project(document)?;
    if method == "asset.resource.list" {
        let target = match (
            params["texture_set_id"].as_u64(),
            params["layer_id"].as_u64(),
        ) {
            (None, None) => None,
            (Some(set), Some(layer)) => Some((set, layer)),
            _ => {
                return Err(
                    "Image inventory needs both texture_set_id and layer_id, or neither".into(),
                );
            }
        };
        let page = resources::image_inventory(
            project,
            target,
            usize::try_from(params["offset"].as_u64().unwrap_or(0))
                .map_err(|_| "Image inventory offset exceeds this platform")?,
            usize::try_from(params["limit"].as_u64().unwrap_or(128))
                .map_err(|_| "Image inventory limit exceeds this platform")?,
            cancel,
        )?;
        let mut response = serde_json::to_value(page).map_err(|e| e.to_string())?;
        response["revision"] = json!(revision);
        return Ok(response);
    }
    let key = text(params, "resource")?;
    image(project, key)?;
    if method == "asset.resource.uses" {
        let offset = usize::try_from(params["offset"].as_u64().unwrap_or(0))
            .map_err(|_| "Image-use offset exceeds this platform")?;
        let limit = usize::try_from(params["limit"].as_u64().unwrap_or(128))
            .map_err(|_| "Image-use limit exceeds this platform")?;
        let mut value =
            serde_json::to_value(resources::image_uses(project, key, offset, limit, cancel)?)
                .map_err(|e| e.to_string())?;
        value["resource"] = json!(key);
        value["revision"] = json!(revision);
        return Ok(value);
    }
    if method != "asset.resource.source.check" {
        return Err("Unknown resource read".into());
    }
    let sources = project
        .resource_sources
        .get(key)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let selected = params["source_id"].as_str();
    if selected.is_some_and(|id| !sources.iter().any(|source| source.identity() == id)) {
        return Err("Unknown tracked image source; inspect sources again".into());
    }
    let mut checks = Vec::new();
    for source in sources
        .iter()
        .filter(|source| selected.is_none_or(|id| source.identity() == id))
    {
        let (state, observed, message) = match observed_hash(root, source, cancel)? {
            Ok(hash) => (
                if hash == key { "unchanged" } else { "changed" },
                Some(hash),
                None,
            ),
            Err(SourceFailure::Missing) => (
                "missing",
                None,
                Some(
                    "Restore the source file or track a replacement; embedded artwork is preserved"
                        .into(),
                ),
            ),
            Err(SourceFailure::Unavailable(message)) => ("unavailable", None, Some(message)),
        };
        checks.push(
            json!({"source_id":source.identity(),"source":source,"state":state,
            "observed_sha256":observed,"message":message}),
        );
    }
    Ok(json!({"revision":revision,"resource":key,"sources":checks}))
}

/// Pure authored members, also admitted inside candidate transactions.
pub(super) fn apply_authored(
    document: &mut Document,
    method: &str,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let key = text(params, "resource")?;
    if method == "asset.resource.replace" {
        let new = text(params, "replacement")?;
        let replacement = resources::replacement_candidate(project(document)?, key, new, cancel)?;
        if let Some(project) = replacement.project {
            document.asset = Some(Arc::new(project));
        }
        return Ok(
            json!({"resource":new,"previous_resource":key,"replaced_uses":replacement.replaced_uses}),
        );
    }
    if method != "asset.resource.source.remove" {
        return Err("Unknown authored resource command".into());
    }
    let id = text(params, "source_id")?;
    tracked(project(document)?, key, id)?;
    let project = Arc::make_mut(document.asset.as_mut().unwrap());
    let sources = project.resource_sources.get_mut(key).unwrap();
    sources.retain(|source| source.identity() != id);
    if sources.is_empty() {
        project.resource_sources.remove(key);
    }
    Ok(json!({"resource":key,"source_id":id,"removed":true}))
}

/// Standalone I/O mutations prepare isolated candidates; never transaction members.
pub(super) fn prepare_source(
    document: &mut Document,
    method: &str,
    params: &Value,
    root: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let key = text(params, "resource")?;
    image(project(document)?, key)?;
    let source = if method == "asset.resource.source.track" {
        let mut source: ResourceSource =
            serde_json::from_value(params["source"].clone()).map_err(|e| e.to_string())?;
        source.validate()?;
        if let ResourceSource::Workspace { path } = &mut source {
            *path = path.replace('\\', "/");
        }
        source
    } else {
        tracked(project(document)?, key, text(params, "source_id")?)?
    };
    let imported = import(root, &source, cancel)?;
    if method == "asset.resource.source.track" {
        if imported.sha256 != key {
            return Err(
                "Source does not match the embedded image; replace the image explicitly first"
                    .into(),
            );
        }
        resources::replacement_candidate(project(document)?, key, key, cancel)?;
        let source_id = source.identity();
        let added = attach(Arc::make_mut(document.asset.as_mut().unwrap()), key, source)?;
        return Ok(json!({"resource":key,"source_id":source_id,"tracked":added}));
    }
    if method != "asset.resource.source.update" {
        return Err("Unknown resource source mutation".into());
    }
    let expected = text(params, "expected_source_sha256")?;
    if imported.sha256 != expected {
        return Err("Image source changed since inspection; check it again before updating".into());
    }
    let new = imported.sha256.clone();
    // Mutations are confined to the worker candidate until complete validation.
    let project = Arc::make_mut(document.asset.as_mut().unwrap());
    project
        .resources
        .entry(new.clone())
        .or_insert_with(|| Arc::new(imported));
    attach(project, &new, source)?;
    let replacement = resources::replacement_candidate(project, key, &new, cancel)?;
    if let Some(project) = replacement.project {
        document.asset = Some(Arc::new(project));
    }
    Ok(
        json!({"resource":new,"previous_resource":key,"source_id":text(params,"source_id")?,
        "replaced_uses":replacement.replaced_uses}),
    )
}
