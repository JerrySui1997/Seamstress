use super::EditorSession;
use crate::{
    asset::{self, AssetProject, Channel, MaterialLayer, MaterialOperation, Selection, Stroke},
    document::Document,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, sync::Arc};

pub(super) type PreparedCommand = (Option<String>, String, Option<crate::bridge::SharedReply>);
mod effects;

impl EditorSession {
    pub fn prepared_request_identity(
        method: &str,
        params: &Value,
    ) -> Result<super::PreparedIdentity, String> {
        let method = if method == "project.load" {
            "project.open"
        } else {
            method
        };
        Ok(super::PreparedIdentity {
            signature: serialized_digest(&(method, params), 4_000_000)?,
            resolved: super::stabilized_paint::api::contains_resolved(params),
            disposal: None,
        })
    }

    pub fn handles_asset_command(&self, method: &str) -> bool {
        method.starts_with("asset.")
            || method.starts_with("library.")
            || method.starts_with("paint.")
            || method.starts_with("selection.")
            || method.starts_with("capabilities.")
            || (method == "history.redo" && self.history.redo_restores_asset())
            || (self.document.asset.is_some()
                && matches!(
                    method,
                    "project.get"
                        | "project.save"
                        | "project.open"
                        | "history.undo"
                        | "history.redo"
                        | "transaction.apply"
                        | "transaction.validate"
                        | "render.status"
                        | "job.status"
                        | "job.cancel"
                ))
    }

    pub fn command(&mut self, method: &str, params: Value, root: &Path) -> Result<Value, String> {
        self.command_shared(method, params, root).to_owned_result()
    }
    /// Actual hosts retain/serialize shared replies. The owned command method
    /// remains an explicit convenience boundary for Rust callers.
    pub fn command_shared(
        &mut self,
        method: &str,
        params: Value,
        root: &Path,
    ) -> crate::bridge::SharedReply {
        match self.command_shared_inner(method, params, root) {
            Ok(reply) => reply,
            Err(error) => crate::bridge::SharedReply::from_owned(Err(error)),
        }
    }
    fn command_shared_inner(
        &mut self,
        method: &str,
        params: Value,
        root: &Path,
    ) -> Result<crate::bridge::SharedReply, String> {
        if let Some(result) = super::schema::discovery::dispatch(
            method,
            &params,
            super::schema::discovery::Host::Unattended { asset: self.document.asset.is_some() },
        ) {
            return Ok(crate::bridge::SharedReply::from_owned(result));
        }
        let method = if method == "project.load" {
            "project.open"
        } else {
            method
        };
        if self.requires_stabilized_preparation(method, &params) {
            return self.wait_prepared_command(
                method,
                params,
                root,
                std::time::Duration::from_secs(9),
            );
        }
        let (request_id, signature, receipt) = self.prepare_command(method, &params)?;
        if let Some(receipt) = receipt {
            return Ok(receipt);
        }
        if request_id.as_ref().is_some_and(|id| {
            self.observations.pending_signature(id).is_some()
                || self.preset_io.pending_signature(id).is_some()
                || self.stabilized_paint.pending_signature(id).is_some()
        }) {
            return Err("Observation request is still pending".into());
        }
        let result = if matches!(
            method,
            "paint.preparation.status" | "paint.preparation.cancel"
        ) {
            self.preparation_command_shared(method, &params)?
        } else {
            crate::bridge::SharedReply::from_owned(self.execute_command(method, &params, root))
        };
        self.remember_shared_command(request_id, signature, result.clone());
        Ok(result)
    }

    /// Blocking convenience for pre-event-loop startup and explicit Rust callers.
    /// Active hosts use defer_stabilized_paint and poll without blocking their UI.
    pub(super) fn wait_prepared_command(
        &mut self,
        method: &str,
        params: Value,
        root: &Path,
        lifetime: std::time::Duration,
    ) -> Result<crate::bridge::SharedReply, String> {
        let (reply, receiver) = crate::bridge::reply_channel();
        let expires_at = std::time::Instant::now() + lifetime;
        self.defer_stabilized_paint(
            crate::bridge::Request {
                prepared_identity: None,
                method: method.into(),
                params,
                reply,
                expires_at,
            },
            root.to_path_buf(),
        );
        loop {
            self.poll_stabilized_paint();
            match receiver.try_recv() {
                Ok(result) => return Ok(result),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err("Preparation response disconnected".into());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            if std::time::Instant::now() >= expires_at {
                return Err(
                    "Preparation RPC deadline exceeded; recover using the same request identity"
                        .into(),
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub(super) fn remember_command(
        &mut self,
        request_id: Option<String>,
        signature: String,
        result: Result<Value, String>,
    ) {
        self.remember_shared_command(
            request_id,
            signature,
            crate::bridge::SharedReply::from_owned(result),
        );
    }
    pub(super) fn remember_shared_command(
        &mut self,
        request_id: Option<String>,
        signature: String,
        result: crate::bridge::SharedReply,
    ) {
        if let Some(id) = request_id {
            // The count window remains512. A separate16MiB cache ceiling keeps
            // terminal results from permanently occupying the64MiB work ledger.
            const RECEIPT_BYTES: usize = 16 * 1024 * 1024;
            let mut retained = self
                .receipts
                .values()
                .map(|(_, reply, _)| reply.retained_bytes())
                .sum::<usize>();
            while !self.receipts.is_empty()
                && (self.receipts.len() >= 512
                    || retained.saturating_add(result.retained_bytes()) > RECEIPT_BYTES)
            {
                if let Some((_, (_, old, _))) = self.receipts.pop_first() {
                    retained = retained.saturating_sub(old.retained_bytes());
                }
            }
            if result.retained_bytes() <= RECEIPT_BYTES {
                self.receipts.insert(id, (signature, result, None));
            }
        }
    }

    pub(super) fn prepare_command(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<PreparedCommand, String> {
        self.prepare_command_inner(method, params, true, None)
    }
    pub(super) fn prepare_command_shallow(
        &mut self,
        method: &str,
        params: &Value,
        identity: Option<&super::PreparedIdentity>,
    ) -> Result<PreparedCommand, String> {
        self.prepare_command_inner(method, params, false, identity)
    }
    fn prepare_command_inner(
        &mut self,
        method: &str,
        params: &Value,
        supplied: bool,
        identity: Option<&super::PreparedIdentity>,
    ) -> Result<PreparedCommand, String> {
        if supplied {
            super::schema::validate_parameters(method, params, false)?;
        } else {
            super::schema::validate_parameter_keys(method, params, false)?;
        }
        self.poll_assets();
        if params
            .get("session_id")
            .is_some_and(|id| id.as_str() != Some(&self.session_id))
        {
            return Err(
                "Session identity changed; inspect the current session before editing".into(),
            );
        }
        let request_id = params
            .get("request_id")
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .ok_or("request_id must be 1–128 characters")
            })
            .transpose()?;
        let signature = match identity {
            Some(identity) => identity.signature.clone(),
            None => serialized_digest(&(method, params), 4_000_000)?,
        };
        if let Some(id) = request_id {
            if params.get("session_id").is_none() {
                return Err("request_id requires session_id from project.get".into());
            }
            if let Some((previous, result, _)) = self.receipts.get(id) {
                if previous != &signature {
                    return Err("request_id was already used for a different command".into());
                }
                return Ok((
                    request_id.map(str::to_string),
                    signature,
                    Some(result.clone()),
                ));
            }
        }
        if let Some(id) = request_id
            && let Some(pending) = self
                .observations
                .pending_signature(id)
                .or_else(|| self.preset_io.pending_signature(id))
                .or_else(|| self.stabilized_paint.pending_signature(id))
                .or_else(|| self.stabilized_paint.known_signature(id))
            && pending != signature
        {
            return Err("request_id was already used for a different command".into());
        }
        Ok((request_id.map(str::to_string), signature, None))
    }

    fn execute_command(
        &mut self,
        method: &str,
        params: &Value,
        root: &Path,
    ) -> Result<Value, String> {
        if Self::is_preset_io(method) {
            return self.preset_command(method, params, root);
        }
        match method {
            "asset.export.plan" => return self.export_plan(params, root),
            "asset.export.template.get" => return self.export_template_get(params, root),
            "asset.export.template.save" => return self.export_template_save(params, root),
            "paint.preparation.status" | "paint.preparation.cancel" => {
                return self.preparation_command(method, params);
            }
            "paint.projector.set" => {
                let set = id(params, "texture_set_id")?;
                let layer = id(params, "layer_id")?;
                let expected = params["expected_revision"]
                    .as_u64()
                    .ok_or("Missing expected_revision")?;
                self.check_revision(expected)?;
                if self.read_only {
                    return Err("Project is open read-only".into());
                }
                let snapshot = self.brush_tool_snapshot(set, layer)?;
                let generation = id(params, "expected_tool_generation")?;
                let projector = serde_json::from_value(params["settings"].clone())
                    .map_err(|e| e.to_string())?;
                let snapshot =
                    self.update_brush_projector(snapshot.binding, generation, projector)?;
                let mut result = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
                result["revision"] = json!(self.revision);
                return Ok(result);
            }
            "paint.exclusion.set" => {
                let set = id(params, "texture_set_id")?;
                let layer = id(params, "layer_id")?;
                self.check_revision(id(params, "expected_revision")?)?;
                if self.read_only {
                    return Err("Project is open read-only".into());
                }
                self.check_brush_input(set, layer).map_err(|error| {
                    error.replace("applying a preset", "changing paint protection")
                })?;
                let current = self.brush_tool_snapshot(set, layer)?;
                let mut settings = current.quick_mask.clone();
                settings.excluded_parts =
                    serde_json::from_value(params["parts"].clone()).map_err(|e| e.to_string())?;
                settings.excluded_selection = params["selection_id"].as_u64();
                let snapshot = self.update_quick_mask(
                    current.binding,
                    id(params, "expected_tool_generation")?,
                    settings,
                )?;
                let mut result = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
                result["revision"] = json!(self.revision);
                return Ok(result);
            }
            "paint.quick_mask.set" => {
                let set = id(params, "texture_set_id")?;
                let layer = id(params, "layer_id")?;
                self.check_revision(id(params, "expected_revision")?)?;
                if self.read_only {
                    return Err("Project is open read-only".into());
                }
                self.check_brush_input(set, layer).map_err(|error| {
                    error.replace("applying a preset", "changing paint protection")
                })?;
                let current = self.brush_tool_snapshot(set, layer)?;
                let mut settings: asset::protection::QuickMaskSettings =
                    serde_json::from_value(params["settings"].clone())
                        .map_err(|e| e.to_string())?;
                settings.excluded_parts = current.quick_mask.excluded_parts.clone();
                settings.excluded_selection = current.quick_mask.excluded_selection;
                let snapshot = self.update_quick_mask(
                    current.binding,
                    id(params, "expected_tool_generation")?,
                    settings,
                )?;
                let mut result = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
                result["revision"] = json!(self.revision);
                return Ok(result);
            }
            "paint.sampling.set" => {
                let set = id(params, "texture_set_id")?;
                let layer = id(params, "layer_id")?;
                self.check_revision(id(params, "expected_revision")?)?;
                if self.read_only {
                    return Err("Project is open read-only".into());
                }
                let current = self.brush_tool_snapshot(set, layer)?;
                let settings = serde_json::from_value(params["settings"].clone())
                    .map_err(|e| e.to_string())?;
                let current = self.update_brush_sampling(
                    current.binding,
                    id(params, "expected_tool_generation")?,
                    settings,
                )?;
                let mut value = serde_json::to_value(current).map_err(|e| e.to_string())?;
                value["revision"] = json!(self.revision);
                return Ok(value);
            }
            "paint.tool.set" => {
                let set = id(params, "texture_set_id")?;
                let layer = id(params, "layer_id")?;
                self.check_revision(id(params, "expected_revision")?)?;
                if self.read_only {
                    return Err("Project is open read-only".into());
                }
                self.check_brush_input(set, layer)?;
                let current = self.brush_tool_snapshot(set, layer)?;
                let settings = serde_json::from_value(params["settings"].clone())
                    .map_err(|e| e.to_string())?;
                let current = self.update_brush_tool(
                    current.binding,
                    id(params, "expected_tool_generation")?,
                    settings,
                )?;
                let mut value = serde_json::to_value(current).map_err(|e| e.to_string())?;
                value["revision"] = json!(self.revision);
                return Ok(value);
            }
            "paint.tool.get" => {
                let snapshot = self
                    .brush_tool_snapshot(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
                let mut result = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
                result["revision"] = json!(self.revision);
                return Ok(result);
            }
            "library.list" | "library.search" | "library.get" => {
                return crate::library::session_query(
                    root,
                    method.trim_start_matches("library."),
                    params,
                );
            }
            "asset.sample" | "asset.diagnostics" | "asset.pick_view" => {
                return self.observation(method, params)?.run();
            }
            "render.status" => {
                return Ok(json!({
                    "revision": self.revision,
                    "ready": self.asset_rendered_revision == Some(self.revision),
                    "material_ready": self.asset_rendered_revision == Some(self.revision),
                    "rendered_revision": self.asset_rendered_revision,
                    "evaluation_stats": self.asset_evaluation_stats,
                    "error": self.asset_error,
                    "gpu_available": self.gpu.is_some(),
                }));
            }
            "job.status" => {
                return serde_json::to_value(self.jobs.status(id(params, "id")?)?)
                    .map_err(|e| e.to_string());
            }
            "capabilities.get" => {
                let version = self
                    .document
                    .asset
                    .as_ref()
                    .map_or(4, |project| crate::asset::archive::project_version(project));
                let project_format = format!("twproj-v{version}");
                let supported_project_formats = (4..=asset::archive::MAX_VERSION)
                    .map(|version| format!("twproj-v{version}"))
                    .collect::<Vec<_>>();
                return Ok(
                    json!({"api_version":1,"asset_texturing":1,"session_id":self.session_id,"channels":Channel::ALL,"mesh_formats":["obj","gltf","glb"],"project_format":project_format,"supported_project_formats":supported_project_formats,"stroke_evaluator_versions":[1,2],"brush_preset_versions":[1,2,3,4],"brush_alignment_modes":["legacy","tangent_plane","fixed_plane","camera_plane"],"explicit_brush_size_units":["object","viewport","texture"],"uv_origin":"lower_left","height_units":"metres","normal_convention":"+Y","limits":{"message_bytes":4_000_000,"layers_per_set":128,"transaction_commands":64},"methods":super::schema::definitions().iter().map(|schema|schema.method).collect::<Vec<_>>(),"schema_method":"capabilities.schema","gpu":self.gpu.as_ref().map(|gpu|json!({"name":gpu.adapter_info.name,"backend":format!("{:?}",gpu.adapter_info.backend),"device_type":format!("{:?}",gpu.adapter_info.device_type),"max_texture_dimension_2d":gpu.device.limits().max_texture_dimension_2d,"max_storage_buffer_bytes":gpu.device.limits().max_storage_buffer_binding_size}))}),
                );
            }
            "capabilities.schema" => {
                let method = string(params, "command")?;
                let schema = super::schema::definitions()
                    .iter()
                    .find(|schema| schema.method == method)
                    .ok_or("Unknown command schema")?;
                return Ok(schema.describe());
            }
            "project.get" => return Ok(self.project_summary()),
            "asset.mesh" => {
                let project = self.asset()?;
                return Ok(
                    json!({"revision":self.revision,"mesh_hash":project.mesh.sha256,"name":project.mesh.name,"bounds":project.mesh.bounds(),"parts":project.mesh.parts,"materials":project.mesh.materials,"vertex_count":project.mesh.vertices.len(),"triangle_count":project.mesh.triangles.len(),"source_polygon_count":project.mesh.source_topology.as_ref().map_or(0,|topology|topology.faces.len())}),
                );
            }
            "asset.pick" => {
                let hit = self
                    .asset()?
                    .mesh
                    .raycast(parse(params, "origin")?, parse(params, "direction")?)?;
                return Ok(json!({"revision":self.revision,"hit":hit}));
            }
            "asset.surface" => {
                let hit = self.asset()?.mesh.surface_point(
                    string(params, "mesh_hash")?,
                    id(params, "triangle")?
                        .try_into()
                        .map_err(|_| "Triangle exceeds index range")?,
                    parse(params, "barycentric")?,
                )?;
                return Ok(json!({"revision":self.revision,"surface":hit}));
            }
            "asset.layers" => {
                return Ok(
                    json!({"revision":self.revision,"layers":self.asset()?.texture_set(id(params,"texture_set_id")?)?.layers.iter().map(layer_summary).collect::<Vec<_>>()}),
                );
            }
            "asset.effect.list" => {
                let scope: asset::effects::EffectScope = parse(params, "scope")?;
                let layer = self
                    .asset()?
                    .layer(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
                return Ok(
                    json!({"revision":self.revision,"scope":scope,"effects":scope.get(layer)}),
                );
            }
            "selection.list" => {
                return Ok(
                    json!({"revision":self.revision,"selections":self.asset()?.selections.iter().map(|s|json!({"id":s.id,"name":s.name,"mesh_hash":s.mesh_hash,"triangle_count":s.triangles.len()})).collect::<Vec<_>>()}),
                );
            }
            "selection.get" => {
                let selected = self
                    .asset()?
                    .selections
                    .iter()
                    .find(|selection| Some(selection.id) == params["selection_id"].as_u64())
                    .ok_or("Unknown selection")?;
                let offset = params["offset"].as_u64().unwrap_or(0) as usize;
                let limit = params["limit"].as_u64().unwrap_or(128) as usize;
                let end = offset.saturating_add(limit).min(selected.triangles.len());
                let triangles = selected.triangles.get(offset..end).unwrap_or(&[]);
                let next = (limit > 0 && end < selected.triangles.len()).then_some(end);
                return Ok(
                    json!({"revision":self.revision,"selection_id":selected.id,"name":selected.name,"mesh_hash":selected.mesh_hash,
                    "total_triangles":selected.triangles.len(),"offset":offset,"next_offset":next,"triangles":triangles}),
                );
            }
            "paint.strokes" => {
                return super::stabilized_paint::api::page(
                    &self.document,
                    params,
                    self.revision,
                    self.stabilized_paint.generated_sources(),
                );
            }
            _ => {}
        }
        let expected = id(params, "expected_revision")?;
        self.check_revision(expected)?;
        if method == "project.open" {
            let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
            self.open_project(
                expected,
                &path,
                params["read_only"].as_bool().unwrap_or(false),
            )?;
            return Ok(self.project_summary());
        }
        if method == "job.cancel" {
            self.jobs.cancel(id(params, "id")?)?;
            return Ok(json!({"revision":self.revision,"cancellation_requested":true}));
        }
        if self.read_only && !matches!(method, "asset.capture" | "asset.export") {
            return Err("Project is open read-only".into());
        }
        match method {
            "asset.capture" => {
                if self.asset_rendered_revision != Some(self.revision) {
                    return Err("Wait for current material evaluation before capturing".into());
                }
                let path = crate::bridge::resolve_path(root, string(params, "path")?, false)?;
                let project = self.document.asset.clone().ok_or("Import a mesh first")?;
                let material = self.observation_material()?;
                let gpu = self
                    .gpu
                    .clone()
                    .ok_or("A hardware GPU is required for capture")?;
                let size = params
                    .get("size")
                    .map(|_| parse(params, "size"))
                    .transpose()?
                    .unwrap_or([1024, 1024]);
                let views: Vec<asset::inspection::CaptureView> = params
                    .get("views")
                    .map(|_| parse(params, "views"))
                    .transpose()?
                    .unwrap_or_else(|| {
                        vec![asset::inspection::CaptureView {
                            name: "front".into(),
                            settings: asset::render::ViewSettings::framed(&project.mesh),
                        }]
                    });
                asset::inspection::validate_views(size, &views)?;
                let id = self.jobs.submit_controlled(
                    expected,
                    path.to_string_lossy().into(),
                    move |control| {
                        asset::inspection::capture_material_bundle(
                            project, material, gpu, expected, &path, size, &views, &control,
                        )
                    },
                )?;
                Ok(json!({"revision":self.revision,"job_id":id,"state":"accepted"}))
            }
            "asset.export" => {
                let path = crate::bridge::resolve_path(root, string(params, "path")?, false)?;
                let preset = params["preset"]
                    .as_str()
                    .unwrap_or("unity_urp_lit")
                    .to_string();
                if !matches!(
                    preset.as_str(),
                    "standard" | "unity_urp_lit" | "unity_urp_unlit"
                ) {
                    return Err("Unknown material export preset".into());
                }
                let resolution = params
                    .get("resolution")
                    .map(|v| serde_json::from_value(v.clone()).map_err(|e| e.to_string()))
                    .transpose()?;
                if let Some(size) = resolution {
                    asset::validate_resolution(size)?;
                }
                let bit_depth = params["bit_depth"].as_u64().unwrap_or(8) as u8;
                let selection = super::exporting::selection(params, root)?;
                let project = self.document.asset.clone().ok_or("Import a mesh first")?;
                asset::export::ExportOptions {
                    resolution,
                    preset: &preset,
                    bit_depth,
                    selection: &selection,
                }
                .plan(&project)?;
                let gpu = self
                    .gpu
                    .clone()
                    .ok_or("A hardware GPU is required for asset export")?;
                let id = self.jobs.submit_controlled(
                    expected,
                    path.to_string_lossy().into(),
                    move |control| {
                        asset::export::export_project_with_options(
                            &project,
                            gpu,
                            expected,
                            &path,
                            asset::export::ExportOptions {
                                resolution,
                                preset: &preset,
                                bit_depth,
                                selection: &selection,
                            },
                            &control,
                        )
                    },
                )?;
                Ok(json!({"revision":self.revision,"job_id":id,"state":"accepted"}))
            }
            "asset.import" => {
                let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
                let mesh = asset::mesh::import(root, &path)?;
                let resolution = params
                    .get("resolution")
                    .map(|v| serde_json::from_value(v.clone()).map_err(|e| e.to_string()))
                    .transpose()?
                    .unwrap_or([2048, 2048]);
                let project = AssetProject::new(mesh, resolution)?;
                self.edit(expected, |doc| doc.set_asset(project))?;
                self.stabilized_paint.clear_provenance();
                self.lease = None;
                Ok(self.project_summary())
            }
            "library.import" | "asset.image.import" => {
                let resource = imported_resource(root, method, params, &|| false)?;
                let hash = resource.sha256.clone();
                self.edit(expected, |doc| {
                    asset_mut(doc)?
                        .resources
                        .insert(hash.clone(), Arc::new(resource));
                    Ok(())
                })?;
                Ok(json!({"revision":self.revision,"resource":hash}))
            }
            "project.save" => {
                let text = string(params, "path")?;
                if params["replace"] == true {
                    let path = crate::bridge::resolve_path(root, text, true)?;
                    let lease = self
                        .lease
                        .as_mut()
                        .filter(|l| l.path == path)
                        .ok_or("Replacement requires this session's owned project")?;
                    lease.save(&self.document)?;
                } else {
                    let path = crate::bridge::resolve_path(root, text, false)?;
                    asset::archive::save_new(&path, &self.document)?;
                    self.lease = Some(asset::archive::ProjectLease::acquire(&path)?);
                }
                Ok(json!({"revision":self.revision,"saved":text}))
            }
            "history.undo" => {
                self.undo(expected)?;
                Ok(self.project_summary())
            }
            "history.redo" => {
                self.redo(expected)?;
                Ok(self.project_summary())
            }
            "transaction.apply" => {
                let results = self.edit(expected, |doc| apply_transaction(doc, params))?;
                Ok(json!({"revision":self.revision,"results":results}))
            }
            "transaction.validate" => {
                let mut candidate = self.document.clone();
                let mut results = apply_transaction(&mut candidate, params)?;
                candidate.validate()?;
                if candidate != self.document {
                    self.revision
                        .checked_add(1)
                        .ok_or("Revision limit reached")?;
                }
                for result in &mut results {
                    result["provisional"] = json!(true);
                }
                Ok(
                    json!({"valid":true,"revision":self.revision,"provisional":true,"results":results}),
                )
            }
            "paint.stroke_file" => {
                let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
                if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
                    return Err("Stroke file exceeds 32 MiB".into());
                }
                let stroke: Value =
                    serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                if super::stabilized_paint::api::contains_resolved(&stroke) {
                    return Err(
                        "Use prepare:true and stroke_sha256 to import resolved strokes".into(),
                    );
                }
                let mut edit = params.clone();
                edit.as_object_mut().unwrap().remove("prepare");
                edit.as_object_mut().unwrap().remove("stroke_sha256");
                edit.as_object_mut()
                    .ok_or("Expected command object")?
                    .remove("path");
                edit["stroke"] = stroke;
                super::schema::validate_parameters("paint.stroke", &edit, false)?;
                let mut result =
                    self.edit(expected, |doc| apply_authored(doc, "paint.stroke", &edit))?;
                result["revision"] = json!(self.revision);
                Ok(result)
            }
            _ => {
                let mut result = self.edit(expected, |doc| apply_authored(doc, method, params))?;
                result["revision"] = json!(self.revision);
                Ok(result)
            }
        }
    }

    pub fn asset(&self) -> Result<&AssetProject, String> {
        self.document
            .asset
            .as_deref()
            .ok_or_else(|| "Import a UV-ready mesh to start asset texturing".into())
    }

    pub(super) fn project_summary(&self) -> Value {
        project_summary_for(
            &self.document,
            self.revision,
            self.read_only,
            &self.session_id,
        )
    }
}
pub(super) fn project_summary_for(
    document: &Document,
    revision: u64,
    read_only: bool,
    session_id: &str,
) -> Value {
    let asset=document.asset.as_ref().map(|project| {
        let mut asset=json!({"mesh":{"name":project.mesh.name,"sha256":project.mesh.sha256,
            "triangles":project.mesh.triangles.len(),"parts":project.mesh.parts,"materials":project.mesh.materials}});
        let sets=project.texture_sets.iter().map(|set| {
            let mut value=json!({"id":set.id,"name":set.name,"material":set.material,"resolution":set.resolution});
            value["layers"]=Value::Array(set.layers.iter().map(layer_summary).collect());
            value
        }).collect();
        asset["texture_sets"]=Value::Array(sets);
        asset["resources"]=Value::Array(project.resources.values().map(|resource| {
            json!({"name":resource.name,"sha256":resource.sha256,"provenance":resource.provenance})
        }).collect());
        asset
    });
    let mut result = json!({"api_version":1,"session_id":session_id,"revision":revision,"read_only":read_only,
        "name":document.name,"kind":if asset.is_some(){"asset"}else{"tile"}});
    // Move already-built arrays/maps into the envelope. Serializing their Value
    // expressions again would temporarily duplicate every variable-length field.
    result["asset"] = asset.unwrap_or(Value::Null);
    result
}

fn layer_summary(layer: &MaterialLayer) -> Value {
    let operation = match &layer.operation {
        MaterialOperation::Paint { strokes, base } => {
            let mut summary = json!({"type":"paint","stroke_count":strokes.len()});
            if let Some(base) = base {
                summary["base_resolution"] = json!(base.resolution);
            }
            summary
        }
        operation => serde_json::to_value(operation).unwrap_or(Value::Null),
    };
    json!({"id":layer.id,"name":layer.name,"enabled":layer.enabled,"parent":layer.parent,
        "opacity":layer.opacity,"blend":layer.blend,"channel_mixing":layer.channel_mixing,"channels":layer.channels,"operation":operation,"effects":layer.effects,
        "mask":{"selection":layer.mask.selection,"image":layer.mask.image,"inverted":layer.mask.inverted,"stroke_count":layer.mask.strokes.len(),"effects":layer.mask.effects}})
}

fn parse<T: serde::de::DeserializeOwned>(params: &Value, key: &str) -> Result<T, String> {
    T::deserialize(params.get(key).ok_or_else(|| format!("Missing {key}"))?)
        .map_err(|error| format!("Invalid {key}: {error}"))
}

fn id(params: &Value, key: &str) -> Result<u64, String> {
    params[key]
        .as_u64()
        .ok_or_else(|| format!("Missing unsigned integer {key}"))
}
fn string<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params[key]
        .as_str()
        .ok_or_else(|| format!("Missing string {key}"))
}
fn asset_mut(document: &mut Document) -> Result<&mut AssetProject, String> {
    document
        .asset
        .as_mut()
        .map(Arc::make_mut)
        .ok_or_else(|| "Import a mesh first".into())
}
fn allocate(document: &mut Document) -> Result<u64, String> {
    let id = document.next_id;
    document.next_id = id
        .checked_add(1)
        .filter(|v| *v < u64::MAX)
        .ok_or("Identity limit reached")?;
    Ok(id)
}

/// Restricted data references only: a prior alias followed by object field names.
/// No expression evaluation, JSON pointers, array indexing or external lookups.
fn resolve_references(value: &Value, aliases: &BTreeMap<String, Value>) -> Result<Value, String> {
    match value {
        Value::Object(fields) if fields.contains_key("$ref") => {
            if fields.len() != 1 {
                return Err("A transaction reference must contain only $ref".into());
            }
            let reference = fields["$ref"].as_str().ok_or("$ref must be a string")?;
            let mut path = reference.split('.');
            let alias = path.next().ok_or("Missing transaction alias")?;
            let keys = path.collect::<Vec<_>>();
            if !valid_alias(alias) || keys.is_empty() || keys.iter().any(|key| !valid_alias(key)) {
                return Err(format!("Malformed transaction reference '{reference}'"));
            }
            let mut result = aliases
                .get(alias)
                .ok_or_else(|| format!("Unknown or forward transaction alias '{alias}'"))?;
            for key in keys {
                result = result
                    .as_object()
                    .and_then(|fields| fields.get(key))
                    .ok_or_else(|| {
                        format!("Missing result field in transaction reference '{reference}'")
                    })?;
            }
            Ok(result.clone())
        }
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| Ok((key.clone(), resolve_references(value, aliases)?)))
            .collect::<Result<serde_json::Map<_, _>, String>>()
            .map(Value::Object),
        Value::Array(items) => items
            .iter()
            .map(|value| resolve_references(value, aliases))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        _ => Ok(value.clone()),
    }
}

fn valid_alias(alias: &str) -> bool {
    !alias.is_empty()
        && alias.len() <= 64
        && alias.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_alphabetic() || byte == b'_' || (index > 0 && byte.is_ascii_digit())
        })
}

pub(super) fn apply_transaction(
    document: &mut Document,
    params: &Value,
) -> Result<Vec<Value>, String> {
    apply_transaction_inner(document, params, &|| false, None, None, None)
}
type AuthoredPreparation<'a> =
    dyn FnMut(&mut Document, &str, &mut Value) -> Result<(), String> + 'a;

pub(super) fn apply_transaction_cancellable(
    document: &mut Document,
    params: &Value,
    cancel: &dyn Fn() -> bool,
    counters: &crate::asset::stabilization::control::Counters,
    capacity: &mut super::stabilized_paint::budget::CandidateBudget,
    prepare: &mut AuthoredPreparation<'_>,
) -> Result<Vec<Value>, String> {
    apply_transaction_inner(
        document,
        params,
        cancel,
        Some(counters),
        Some(capacity),
        Some(prepare),
    )
}
fn apply_transaction_inner(
    document: &mut Document,
    params: &Value,
    cancel: &dyn Fn() -> bool,
    counters: Option<&crate::asset::stabilization::control::Counters>,
    mut capacity: Option<&mut super::stabilized_paint::budget::CandidateBudget>,
    mut prepare: Option<&mut AuthoredPreparation<'_>>,
) -> Result<Vec<Value>, String> {
    let commands = params["commands"]
        .as_array()
        .filter(|commands| !commands.is_empty() && commands.len() <= 64)
        .ok_or("Transaction needs 1–64 authored commands")?;
    let mut aliases = BTreeMap::new();
    let mut results = Vec::with_capacity(commands.len());
    for command in commands {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        let method = string(command, "method")?;
        let alias = command
            .get("as")
            .map(|alias| {
                let alias = alias
                    .as_str()
                    .filter(|alias| valid_alias(alias))
                    .ok_or("Transaction alias must be a 1–64 character ASCII identifier")?;
                if aliases.contains_key(alias) {
                    return Err(format!("Duplicate transaction alias '{alias}'"));
                }
                Ok(alias)
            })
            .transpose()?;
        let _resolved_capacity = capacity
            .as_ref()
            .map(|budget| budget.temporary_json(&command["params"], cancel))
            .transpose()?;
        let mut resolved = resolve_references(&command["params"], &aliases)?;
        super::schema::validate_parameters(method, &resolved, true)?;
        if let Some(prepare) = prepare.as_mut() {
            prepare(document, method, &mut resolved)?;
        }
        // Only apply_authored's explicit command set may touch this candidate.
        // File operations, jobs and nested transactions never execute here.
        let result = match counters {
            Some(counters) => apply_authored_with_work(
                document,
                method,
                &resolved,
                cancel,
                counters,
                capacity.as_deref_mut(),
            )?,
            None => apply_authored_cancellable(document, method, &resolved, cancel)?,
        };
        if let Some(counters) = counters {
            document.validate_with_work(cancel, counters, capacity.as_ref().unwrap().scratch())?;
        }
        if let Some(alias) = alias {
            aliases.insert(alias.to_string(), result.clone());
        }
        results.push(result);
    }
    Ok(results)
}

pub(super) fn apply_authored(
    document: &mut Document,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    apply_authored_cancellable(document, method, params, &|| false)
}
pub(super) fn apply_authored_cancellable(
    document: &mut Document,
    method: &str,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    apply_authored_with_work(
        document,
        method,
        params,
        cancel,
        &crate::asset::stabilization::control::Counters::default(),
        None,
    )
}
pub(super) fn apply_authored_with_work(
    document: &mut Document,
    method: &str,
    params: &Value,
    cancel: &dyn Fn() -> bool,
    counters: &crate::asset::stabilization::control::Counters,
    mut capacity: Option<&mut super::stabilized_paint::budget::CandidateBudget>,
) -> Result<Value, String> {
    if let Some(capacity) = capacity.as_mut() {
        capacity.before_command(document, method, params, cancel)?;
    }
    let result = apply_authored_inner(document, method, params, cancel, counters)?;
    if let Some(capacity) = capacity {
        capacity.after_command(document, cancel)?;
    }
    Ok(result)
}
fn apply_authored_inner(
    document: &mut Document,
    method: &str,
    params: &Value,
    cancel: &dyn Fn() -> bool,
    counters: &crate::asset::stabilization::control::Counters,
) -> Result<Value, String> {
    if cancel() {
        return Err("Stroke preparation cancelled".into());
    }
    match method {
        "asset.effect.add"
        | "asset.effect.update"
        | "asset.effect.remove"
        | "asset.effect.move"
        | "asset.effect.duplicate" => effects::apply(document, method, params),
        "asset.resource.replace" | "asset.resource.source.remove" => {
            super::resource_updates::apply_authored(document, method, params, cancel)
        }
        "asset.layer.add" => {
            let set = id(params, "texture_set_id")?;
            let next = allocate(document)?;
            let mut layer =
                MaterialLayer::new(next, string(params, "name")?, parse(params, "operation")?);
            if let Some(channels) = params.get("channels") {
                layer.channels =
                    serde_json::from_value(channels.clone()).map_err(|e| e.to_string())?;
            }
            layer.parent = params
                .get("parent")
                .filter(|v| !v.is_null())
                .map(|v| v.as_u64().ok_or("Invalid parent ID"))
                .transpose()?;
            asset_mut(document)?
                .texture_set_mut(set)?
                .layers
                .push(layer);
            Ok(json!({"selected_layer":next,"texture_set_id":set}))
        }
        "asset.layer.update" => {
            let layer = asset_mut(document)?
                .layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
            // Decode only supplied fields. A scalar edit must not serialize and
            // reallocate every authoritative dab already owned by this layer.
            update_field(&mut layer.name, params, "name")?;
            update_field(&mut layer.enabled, params, "enabled")?;
            update_field(&mut layer.parent, params, "parent")?;
            update_field(&mut layer.opacity, params, "opacity")?;
            update_field(&mut layer.blend, params, "blend")?;
            update_field(&mut layer.channel_mixing, params, "channel_mixing")?;
            update_field(&mut layer.channels, params, "channels")?;
            update_field(&mut layer.operation, params, "operation")?;
            update_field(&mut layer.mask, params, "mask")?;
            Ok(json!({"selected_layer":layer.id}))
        }
        "asset.layer.mask.update" => {
            let layer = asset_mut(document)?
                .layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
            update_mask_metadata(&mut layer.mask, params)?;
            Ok(json!({"selected_layer":layer.id}))
        }
        "asset.layer.remove" | "asset.layer.duplicate" => {
            let set = id(params, "texture_set_id")?;
            let target = id(params, "layer_id")?;
            let layers = &asset_mut(document)?.texture_set(set)?.layers;
            if !layers.iter().any(|l| l.id == target) {
                return Err("Unknown material layer".into());
            }
            let mut descendants = std::collections::HashSet::from([target]);
            loop {
                let previous = descendants.len();
                for layer in layers {
                    if layer.parent.is_some_and(|p| descendants.contains(&p)) {
                        descendants.insert(layer.id);
                    }
                }
                if previous == descendants.len() {
                    break;
                }
            }
            if method.ends_with("remove") {
                asset_mut(document)?
                    .texture_set_mut(set)?
                    .layers
                    .retain(|l| !descendants.contains(&l.id));
                return Ok(json!({"removed":target}));
            }
            let mut copies = layers
                .iter()
                .filter(|l| descendants.contains(&l.id))
                .cloned()
                .collect::<Vec<_>>();
            let mut ids = BTreeMap::new();
            for layer in &copies {
                ids.insert(layer.id, allocate(document)?);
            }
            for layer in &mut copies {
                layer.id = ids[&layer.id];
                for effect in layer.effects.iter_mut().chain(&mut layer.mask.effects) {
                    effect.id = allocate(document)?;
                }
                layer.parent = layer.parent.map(|p| ids.get(&p).copied().unwrap_or(p));
                layer.name.push_str(" copy");
            }
            let layers = &mut asset_mut(document)?.texture_set_mut(set)?.layers;
            let position = layers
                .iter()
                .position(|l| l.id == target)
                .ok_or("Missing layer")?
                + 1;
            layers.splice(position..position, copies);
            Ok(json!({"selected_layer":ids[&target]}))
        }
        "asset.layer.move" => {
            let layers = &mut asset_mut(document)?
                .texture_set_mut(id(params, "texture_set_id")?)?
                .layers;
            let target = id(params, "layer_id")?;
            let from = layers
                .iter()
                .position(|l| l.id == target)
                .ok_or("Unknown layer")?;
            let destination = id(params, "destination")? as usize;
            if destination >= layers.len() {
                return Err("Layer destination is outside stack".into());
            }
            let layer = layers.remove(from);
            layers.insert(destination, layer);
            Ok(json!({"selected_layer":target}))
        }
        "asset.resolution" => {
            let resolution = parse(params, "resolution")?;
            asset::validate_resolution(resolution)?;
            asset_mut(document)?
                .texture_set_mut(id(params, "texture_set_id")?)?
                .resolution = resolution;
            Ok(json!({"resolution":resolution}))
        }
        "paint.stroke" => {
            let stroke: Stroke = parse(params, "stroke")?;
            let project = asset_mut(document)?;
            project.validate_strokes_with_work(std::slice::from_ref(&stroke), cancel, counters)?;
            let layer =
                project.layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
            let strokes = if params["mask"] == true {
                &mut layer.mask.strokes
            } else {
                let MaterialOperation::Paint { strokes, .. } = &mut layer.operation else {
                    return Err("Select a Paint layer before drawing".into());
                };
                strokes
            };
            strokes.push(stroke);
            Ok(json!({"selected_layer":layer.id,"stroke_count":strokes.len()}))
        }
        "paint.remove_stroke" => {
            let layer = asset_mut(document)?
                .layer_mut(id(params, "texture_set_id")?, id(params, "layer_id")?)?;
            let MaterialOperation::Paint { strokes, .. } = &mut layer.operation else {
                return Err("Select a paint layer".into());
            };
            let index = id(params, "index")? as usize;
            if index >= strokes.len() {
                return Err("Unknown stroke index".into());
            }
            strokes.remove(index);
            Ok(json!({"selected_layer":layer.id}))
        }
        "selection.create" => {
            let next = allocate(document)?;
            let project = asset_mut(document)?;
            let mesh_hash = string(params, "mesh_hash")?.to_string();
            if mesh_hash != project.mesh.sha256 {
                return Err("Selection mesh binding is stale".into());
            }
            let triangles = if let Some(value) = params.get("triangles") {
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?
            } else {
                let kind = string(params, "kind")?;
                let targets: std::collections::BTreeSet<u64> = if params.get("targets").is_some() {
                    parse(params, "targets")?
                } else {
                    [id(params, "target")?].into_iter().collect()
                };
                if targets.is_empty() || targets.len() > 4096 {
                    return Err("Select between 1 and 4096 surface targets".into());
                }
                let islands = if kind == "uv_island" {
                    Some(project.mesh.uv_islands()?)
                } else {
                    None
                };
                if !matches!(kind, "part" | "material" | "uv_island") {
                    return Err("Selection kind must be part, material or uv_island".into());
                }
                let count = match kind {
                    "part" => project.mesh.parts.len() as u64,
                    "material" => project.mesh.materials.len() as u64,
                    _ => islands
                        .as_ref()
                        .and_then(|values| values.iter().max())
                        .map(|id| u64::from(*id) + 1)
                        .unwrap_or(0),
                };
                if targets.iter().any(|target| *target >= count) {
                    return Err("Surface selection target is outside the mesh".into());
                }
                project
                    .mesh
                    .triangles
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| {
                        let value = match kind {
                            "part" => t.part,
                            "material" => t.material,
                            _ => islands.as_ref().map(|v| v[i]).unwrap_or(u32::MAX),
                        };
                        targets.contains(&(value as u64)).then_some(i as u32)
                    })
                    .collect()
            };
            project.selections.push(Selection {
                id: next,
                name: string(params, "name")?.into(),
                mesh_hash,
                triangles,
            });
            Ok(json!({"selection_id":next}))
        }
        "selection.split" => {
            let source_id = id(params, "selection_id")?;
            let name = string(params, "name")?.trim();
            if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
                return Err("Enter a selection name of 1–120 characters".into());
            }
            let project = document.asset.as_ref().ok_or("Import a mesh first")?;
            if string(params, "mesh_hash")? != project.mesh.sha256 {
                return Err("Selection mesh binding is stale".into());
            }
            let index = project.selections.iter().position(|group| group.id == source_id)
                .ok_or("Unknown polygroup")?;
            let path = parse(params, "path")?;
            let (kept, created) = asset::polygroup_split::split(
                &project.mesh, &project.selections[index], path, cancel,
            )?;
            let next = allocate(document)?;
            let project = asset_mut(document)?;
            project.selections[index].triangles = kept;
            project.selections.push(Selection {
                id: next, name: name.into(), mesh_hash: project.mesh.sha256.clone(), triangles: created,
            });
            Ok(json!({"selection_id":next,"source_selection_id":source_id}))
        }
        "selection.update" => {
            let selection_id = id(params, "selection_id")?;
            let project = asset_mut(document)?;
            let selection = project
                .selections
                .iter_mut()
                .find(|selection| selection.id == selection_id)
                .ok_or("Unknown selection")?;
            if let Some(name) = params.get("name") {
                let name = name.as_str().ok_or("Selection name must be text")?.trim();
                if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
                    return Err("Enter a selection name of 1–120 characters".into());
                }
                selection.name = name.into();
            }
            if params.get("triangles").is_some() {
                if string(params, "mesh_hash")? != project.mesh.sha256 {
                    return Err("Selection mesh binding is stale".into());
                }
                let mut triangles: Vec<u32> = parse(params, "triangles")?;
                if triangles.is_empty() || triangles.iter().any(|&i| i as usize >= project.mesh.triangles.len()) {
                    return Err("Choose one or more triangles on the current mesh".into());
                }
                triangles.sort_unstable();
                triangles.dedup();
                selection.triangles = triangles;
            } else if params.get("name").is_none() {
                return Err("Supply a selection name or replacement triangles".into());
            }
            Ok(json!({"selection_id":selection_id}))
        }
        "selection.remove" => {
            let target = id(params, "selection_id")?;
            let project = asset_mut(document)?;
            if project
                .texture_sets
                .iter()
                .flat_map(|s| &s.layers)
                .any(|l| l.mask.selection == Some(target))
            {
                return Err("Selection is used by a layer mask; remove its binding first".into());
            }
            let index = project
                .selections
                .iter()
                .position(|s| s.id == target)
                .ok_or("Unknown selection")?;
            project.selections.remove(index);
            Ok(json!({"removed":target}))
        }
        _ => Err(format!("Unknown authored asset command {method}")),
    }
}

/// Shared file admission for synchronous legacy edits and prepared candidates.
pub(super) fn imported_resource(
    root: &Path,
    method: &str,
    params: &Value,
    cancelled: &dyn Fn() -> bool,
) -> Result<asset::Resource, String> {
    if cancelled() {
        return Err("Resource import cancelled".into());
    }
    if method == "library.import" {
        let resource = crate::library::selected_image(root, params)?;
        if cancelled() {
            return Err("Resource import cancelled".into());
        }
        return Ok(resource);
    }
    let path = crate::bridge::resolve_path(root, string(params, "path")?, true)?;
    use std::io::Read;
    let mut file = std::fs::File::open(&path).map_err(|error| error.to_string())?;
    const LIMIT: usize = 256 * 1024 * 1024;
    if file.metadata().map_err(|error| error.to_string())?.len() > LIMIT as u64 {
        return Err("Image input exceeds 256 MiB".into());
    }
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if cancelled() {
            return Err("Resource import cancelled".into());
        }
        let count = file.read(&mut chunk).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        if count > LIMIT - bytes.len() {
            return Err("Image input exceeds 256 MiB".into());
        }
        bytes
            .try_reserve_exact(count)
            .map_err(|error| error.to_string())?;
        bytes.extend_from_slice(&chunk[..count]);
    }
    crate::pixels::Pixels::decode(&bytes)?;
    if cancelled() {
        return Err("Resource import cancelled".into());
    }
    Ok(asset::Resource {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        provenance: params
            .get("provenance")
            .and_then(Value::as_str)
            .map(str::to_string),
        bytes: Arc::new(bytes),
    })
}

#[cfg(test)]
thread_local! {
    pub(super) static DIGEST_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Serialize directly into the digest without retaining a second JSON payload.
pub(super) fn serialized_digest(
    value: &impl serde::Serialize,
    limit: usize,
) -> Result<String, String> {
    struct DigestWriter {
        hash: Sha256,
        remaining: usize,
    }
    impl std::io::Write for DigestWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.remaining {
                return Err(std::io::Error::other(
                    "Serialized command exceeds message limit",
                ));
            }
            #[cfg(test)]
            DIGEST_BYTES.with(|count| count.set(count.get().saturating_add(bytes.len())));
            self.remaining -= bytes.len();
            self.hash.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = DigestWriter {
        hash: Sha256::new(),
        remaining: limit,
    };
    serde_json::to_writer(&mut writer, value).map_err(|error| error.to_string())?;
    Ok(format!("{:x}", writer.hash.finalize()))
}

pub(super) fn update_mask_metadata(mask: &mut asset::Mask, params: &Value) -> Result<(), String> {
    if !["selection", "image", "inverted"]
        .iter()
        .any(|key| params.get(*key).is_some())
    {
        return Err("Mask metadata update requires selection, image or inverted".into());
    }
    update_field(&mut mask.selection, params, "selection")?;
    update_field(&mut mask.image, params, "image")?;
    update_field(&mut mask.inverted, params, "inverted")?;
    Ok(())
}

fn update_field<T: serde::de::DeserializeOwned>(
    target: &mut T,
    params: &Value,
    key: &str,
) -> Result<(), String> {
    if let Some(value) = params.get(key) {
        *target = T::deserialize(value).map_err(|error| error.to_string())?;
    }
    Ok(())
}
