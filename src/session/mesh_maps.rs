//! Mesh-map actions use the existing isolated prepared-authoring candidate.
use crate::asset::stabilization::control::WorkControl;
use crate::{
    asset::{self, mesh_maps::*},
    document::Document,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, sync::Arc};

fn id(params: &Value, key: &str) -> Result<u64, String> {
    params[key].as_u64().ok_or_else(|| format!("Missing {key}"))
}
fn digest(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<String, String> {
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(64 * 1024) {
        if cancel() {
            return Err("Mesh-map preparation cancelled".into());
        }
        hash.update(chunk);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn inspect(
    document: &Document,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let project = document.asset.as_ref().ok_or("Import a mesh first")?;
    let kind: MeshMapKind =
        serde_json::from_value(params["kind"].clone()).map_err(|e| e.to_string())?;
    let inspection = inspect_map(
        project,
        id(params, "texture_set_id")?,
        id(params, "layer_id")?,
        kind,
        params["preview"] != false,
        cancel,
    )?;
    serde_json::to_value(inspection).map_err(|e| e.to_string())
}

pub(super) fn apply(
    document: &mut Document,
    method: &str,
    params: &Value,
    root: &Path,
    revision: u64,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<Value, String> {
    let set_id = id(params, "texture_set_id")?;
    let layer_id = id(params, "layer_id")?;
    let project = document.asset.as_ref().ok_or("Import a mesh first")?;
    let layer = project.layer(set_id, layer_id)?;
    let asset::MaterialOperation::MeshMaps(source) = &layer.operation else {
        return Err("Select a Mesh maps layer".into());
    };
    let set = project.texture_set(set_id)?;
    let (bounds_min, bounds_max) = project.mesh.bounds();
    let mut settings = source.settings.clone();
    let mut bindings = BTreeMap::new();
    let mut resources = Vec::new();
    let mut covered_texels = None;
    let peak_bytes;
    if method == "asset.mesh_map.generate" {
        if let Some(value) = params.get("settings") {
            settings = serde_json::from_value(value.clone())
                .map_err(|e| format!("Invalid mesh-map settings: {e}"))?;
        }
        let baked = bake(project, set_id, &settings, cancel, &control.scratch)?;
        covered_texels = Some(baked.covered_texels);
        peak_bytes = Some(baked.peak_bytes);
        let selection_sha256 = settings
            .selection
            .map(|id| asset::mesh_maps::selection_hash(project, id, cancel))
            .transpose()?;
        for (kind, bytes) in baked.maps {
            let hash = digest(&bytes, cancel)?;
            bindings.insert(
                kind,
                MeshMapBinding {
                    resource: hash.clone(),
                    mesh_hash: project.mesh.sha256.clone(),
                    texture_set_id: set_id,
                    material: set.material,
                    uv_set: 0,
                    resolution: settings.resolution,
                    bounds_min,
                    bounds_max,
                    selection_sha256: selection_sha256.clone(),
                    provenance: MeshMapProvenance::Generated {
                        algorithm_version: 1,
                        source_revision: revision,
                        settings: settings.clone(),
                    },
                },
            );
            resources.push(asset::Resource {
                name: format!("{} · {}", project.mesh.name, kind.label()),
                sha256: hash,
                provenance: Some("Current-mesh geometry map v1".into()),
                bytes: Arc::new(bytes),
            });
        }
    } else if method == "asset.mesh_map.import" {
        let kind: MeshMapKind =
            serde_json::from_value(params["kind"].clone()).map_err(|e| e.to_string())?;
        let spec: ImportSpec = serde_json::from_value(params["source"].clone())
            .map_err(|e| format!("Invalid mesh-map import context: {e}"))?;
        let path = crate::bridge::resolve_path(
            root,
            params["path"].as_str().ok_or("Missing map path")?,
            true,
        )?;
        let bytes =
            asset::brush_presets::read_prepared(&path, MAX_OUTPUT_BYTES, cancel, &mut |size| {
                if size <= MAX_OUTPUT_BYTES {
                    Ok(())
                } else {
                    Err("Mesh-map import input exceeds128MiB".into())
                }
            })?;
        let imported = import_map(
            project,
            set_id,
            kind,
            bytes,
            &spec,
            cancel,
            &control.scratch,
        )?;
        peak_bytes = Some(imported.peak_bytes);
        bindings.insert(kind, imported.binding);
        resources.push(imported.resource);
    } else {
        return Err("Unsupported mesh-map action".into());
    }
    if cancel() {
        return Err("Mesh-map preparation cancelled".into());
    }
    let project = Arc::make_mut(document.asset.as_mut().unwrap());
    for resource in resources {
        project
            .resources
            .insert(resource.sha256.clone(), Arc::new(resource));
    }
    let asset::MaterialOperation::MeshMaps(source) =
        &mut project.layer_mut(set_id, layer_id)?.operation
    else {
        unreachable!()
    };
    source.settings = settings;
    source.bindings.extend(bindings);
    // Old immutable payloads remain pinned by Undo snapshots, but orphaned map
    // resources do not accumulate in the current document after each rebake.
    let used: std::collections::BTreeSet<_> = project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .filter_map(|layer| {
            if let asset::MaterialOperation::MeshMaps(source) = &layer.operation {
                Some(source)
            } else {
                None
            }
        })
        .flat_map(|source| source.bindings.values().map(|b| b.resource.clone()))
        .collect();
    project
        .resources
        .retain(|key, resource| !is_blob(&resource.bytes) || used.contains(key));
    Ok(
        json!({"selected_layer":layer_id,"texture_set_id":set_id,"layer_id":layer_id,"covered_texels":covered_texels,"peak_bytes":peak_bytes,"roles":project.layer(set_id,layer_id).ok().and_then(|layer|if let asset::MaterialOperation::MeshMaps(source)=&layer.operation{Some(source.bindings.keys().copied().collect::<Vec<_>>())}else{None})}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::EditorSession;
    fn fixture() -> (EditorSession, std::path::PathBuf) {
        let mesh = asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "mesh map session",
        )
        .unwrap();
        let mut project = asset::AssetProject::new(mesh, [8, 8]).unwrap();
        project.texture_sets[0]
            .layers
            .push(asset::MaterialLayer::new(
                2,
                "Mesh maps",
                asset::MaterialOperation::MeshMaps(Default::default()),
            ));
        let mut document = Document::default();
        document.set_asset(project).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-mesh-maps-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        (EditorSession::new(document), root)
    }
    fn call(
        session: &mut EditorSession,
        root: &Path,
        method: &str,
        mut params: Value,
    ) -> Result<Value, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        params["session_id"] = json!(session.session_id);
        params["expected_revision"] = json!(session.revision);
        params["request_id"] = json!(format!(
            "maps-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        session.command(method, params, root)
    }
    #[test]
    fn mesh_maps_generate_inspect_undo_and_redo_share_one_guarded_session() {
        let (mut session, root) = fixture();
        let before = session.document.clone();
        assert!(session.requires_stabilized_preparation(
            "asset.layer.update",
            &json!({"texture_set_id":1,"layer_id":2,"enabled":false})
        ));
        let result = call(
            &mut session,
            &root,
            "asset.mesh_map.generate",
            json!({"texture_set_id":1,"layer_id":2,"settings":{"resolution":[8,8],"ao_samples":8}}),
        )
        .unwrap();
        assert_eq!(result["revision"], 1);
        assert_eq!(result["roles"].as_array().unwrap().len(), 4);
        let generated = session.document.clone();
        let inspected = call(
            &mut session,
            &root,
            "asset.mesh_map.inspect",
            json!({"texture_set_id":1,"layer_id":2,"kind":"ao","preview":false}),
        )
        .unwrap();
        assert_eq!(inspected["revision"], 1);
        assert_eq!(inspected["minimum"], json!([1., 1., 1.]));
        assert!(inspected.get("preview").is_none());
        call(&mut session, &root, "history.undo", json!({})).unwrap();
        assert!(
            session.document == before,
            "Undo must restore the unbaked layer"
        );
        call(&mut session, &root, "history.redo", json!({})).unwrap();
        assert!(
            session.document == generated,
            "Redo must restore identical immutable maps"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn mesh_maps_import_rejects_wrong_context_atomically_then_recovers() {
        let (mut session, root) = fixture();
        let before = session.document.clone();
        let bytes = encode_blob(MeshMapKind::Ao, [1, 1], &[[0.25, 0.25, 0.25, 1.]], &|| {
            false
        })
        .unwrap();
        std::fs::write(root.join("ao.twmap"), bytes).unwrap();
        let project = session.asset().unwrap();
        let (min, max) = project.mesh.bounds();
        let hash = project.mesh.sha256.clone();
        let mut params = json!({"texture_set_id":1,"layer_id":2,"kind":"ao","path":"ao.twmap","source":{"mesh_hash":"0".repeat(64),"bounds_min":min,"bounds_max":max,"encoding":"canonical","curvature_scale":1.}});
        assert!(call(&mut session, &root, "asset.mesh_map.import", params.clone()).is_err());
        assert_eq!(session.revision, 0);
        assert!(
            session.document == before,
            "Rejected import cannot modify document/history"
        );
        params["source"]["mesh_hash"] = json!(hash);
        call(&mut session, &root, "asset.mesh_map.import", params).unwrap();
        assert_eq!(session.revision, 1);
        let inspect = call(
            &mut session,
            &root,
            "asset.mesh_map.inspect",
            json!({"texture_set_id":1,"layer_id":2,"kind":"ao","preview":false}),
        )
        .unwrap();
        assert_eq!(inspect["minimum"], json!([0.25, 0.25, 0.25]));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
