use super::Workbench;
use crate::{
    bridge,
    document::{Document, Operation},
    presets,
};
use serde_json::{Value, json};
use std::path::Path;

fn normalize_new_reconstruction(operation: &mut Operation) {
    if let Operation::Reconstruction {
        settings, state, ..
    } = operation
        && state.is_none()
        && !settings.imported_geometry
        && settings.surface.is_none()
    {
        settings.surface = Some(Default::default());
    }
}

impl Workbench {
    pub fn start_bridge(&mut self, workspace: &Path, session_file: &Path) -> Result<(), String> {
        self.bridge = Some(bridge::Bridge::start(workspace, session_file)?);
        Ok(())
    }
    pub(super) fn poll_agents(&mut self) {
        self.publish_brush_input();
        self.poll_native_preparations();
        self.session.poll_presets();
        self.poll_brush_presets();
        self.session.poll_observations();
        loop {
            let next = self.bridge.as_ref().and_then(|b| {
                b.requests
                    .try_recv()
                    .ok()
                    .map(|r| (r, b.session.workspace.clone()))
            });
            let Some((mut request, root)) = next else {
                break;
            };
            if !request.is_current() {
                continue;
            }
            self.publish_brush_input();
            if request.method == "live_link.poll" {
                self.handle_blender_poll(request, &root);
                continue;
            }
            if matches!(
                request.method.as_str(),
                "paint.preparation.status" | "paint.preparation.cancel"
            ) {
                let result =
                    self.session
                        .command_shared(&request.method, request.params.take(), &root);
                let _ = request.reply.send_shared(result);
                continue;
            }
            if self.session.requires_stabilized_request(&request) {
                self.defer_agent_asset_command(request, root);
                continue;
            }
            if crate::session::EditorSession::is_preset_io(&request.method) {
                self.session.defer_preset(request, root, false);
                continue;
            }
            if crate::session::EditorSession::is_observation(&request.method) {
                self.session.defer_observation(request);
                continue;
            }
            let result = self.handle_agent(&request.method, request.params.take(), &root);
            let _ = request.reply.send(result);
        }
    }
    pub fn handle_agent(
        &mut self,
        method: &str,
        params: Value,
        root: &Path,
    ) -> Result<Value, String> {
        use crate::session::schema::discovery::{Host, dispatch};
        if let Some(result) = dispatch(method, &params, Host::Native { asset: self.session.document.asset.is_some() }) {
            return result;
        }
        self.publish_brush_input();
        if method.starts_with("live_link.") {
            return self.blender_link_command(method, &params, root);
        }
        let open_asset = matches!(method, "project.open" | "project.load")
            && (self.session.document.asset.is_some()
                || params["path"]
                    .as_str()
                    .is_some_and(|p| p.to_lowercase().ends_with(".twproj")));
        if self.session.handles_asset_command(method) || open_asset {
            let revision = self.session.revision;
            let file = params["path"].as_str().map(|path| root.join(path));
            let set = params["texture_set_id"].as_u64();
            let result = self.session.command(method, params, root);
            if result.is_ok() && matches!(method, "project.open" | "project.load" | "asset.import")
            {
                self.asset_ui.reset_document_drafts();
            }
            if self.session.revision != revision {
                self.error = None;
                if let Ok(value) = &result {
                    self.selected = value["selected_layer"].as_u64().or(self.selected);
                    if method != "paint.preset.apply" {
                        self.focus_asset_set(set);
                    }
                }
            }
            if result.is_ok() && matches!(method, "project.open" | "project.load" | "project.save")
            {
                self.workspace.project_path = file.clone();
                self.workspace.saved = Some(self.session.document.clone());
                if method == "project.save" {
                    if let Some(path) = &file {
                        self.preferences_saved(path);
                    }
                } else {
                    self.preferences_document_opened(file.as_deref());
                }
            }
            if result.is_ok() && method == "asset.import" {
                self.workspace.project_path = None;
                self.workspace.saved = None;
                self.selected = None;
                self.preferences_document_opened(None);
            }
            return result;
        }
        if let Some(result) = self.reconstruction_read_api(method, &params) {
            return result;
        }
        match method {
            "view.get" => {
                let regions: serde_json::Map<String, Value> = self
                    .workspace
                    .regions
                    .iter()
                    .map(|(name, r)| (name.clone(), json!([r.min.x, r.min.y, r.max.x, r.max.y])))
                    .collect();
                return Ok(
                    json!({"asset":self.asset_view_state(),"recovery":self.recovery_view_state(),"inspector":self.workspace.inspector,"settings":{"open":self.settings_is_open(),"section":self.preferences.section,"theme":self.settings().theme,"ui_scale":self.settings().ui_scale,"preview_max_side":self.settings().preview_max_side,"viewport_size":self.preferences.viewport_size},"reconstruction":self.reconstruction_view_state(),"preview":self.workspace.preview,"mode":format!("{:?}",self.workspace.mode).to_lowercase(),"browser":self.workspace.browser,"regions":regions,"gpu_available":self.material_renderer.is_some(),"gpu_device":self.workspace.gpu_device,"gpu_error":self.workspace.gpu_error,"maps":self.session.document.material.maps.iter().map(|(slot,a)|json!({"slot":slot,"name":a.name,"sha256":a.sha256})).collect::<Vec<_>>()}),
                );
            }
            "job.status" => {
                return serde_json::to_value(
                    self.session
                        .jobs
                        .status(params["id"].as_u64().ok_or("Missing job id")?)?,
                )
                .map_err(|e| e.to_string());
            }
            "project.get" => {
                let mut layers = Value::Array(self.session.document.layers.iter().map(|layer| {
                    if let Operation::Reconstruction{settings,state,sources}=&layer.operation {
                        let maps:serde_json::Map<String,Value>=sources.maps.iter().map(|(slot,a)|(serde_json::to_value(slot).unwrap().as_str().unwrap().to_string(),json!({"name":a.name,"sha256":a.sha256}))).collect();
                        json!({"id":layer.id,"name":layer.name,"enabled":layer.enabled,"operation":{"type":"reconstruction","settings":settings,"state":state.as_ref().map(|b|json!({"summary":true,"input_hash":b.input_hash,"stack_hash":b.stack_hash,"saved_results":b.bundle.is_some()})),"sources":{"maps":maps}}})
                    }else{serde_json::to_value(layer).unwrap()}
                }).collect());
                if let Some(layers) = layers.as_array_mut() {
                    for layer in layers {
                        if let Some(mask) = layer["operation"]["mask"].as_object_mut() {
                            mask.remove("encoded_base64");
                        }
                    }
                }
                return Ok(
                    json!({"api_version":1,"revision":self.session.revision,"reconstruction":self.reconstruction_summary(),"name":self.session.document.name,"layers":layers,"source":self.session.document.source.as_ref().map(|s|json!({"name":s.name,"sha256":s.sha256})),"workspace":root}),
                );
            }
            "preset.list" => {
                return Ok(
                    json!({"presets":presets::catalog().iter().map(|p|json!({"id":p.id,"name":p.name,"description":p.description})).collect::<Vec<_>>()}),
                );
            }
            "render.status" => {
                return Ok(
                    json!({"revision":self.session.revision,"ready":self.render_ready(),"material_ready":self.render_ready()&&self.evaluation.as_ref().is_some_and(|e|e.reconstruction_issues.is_empty()),"material_layer":self.evaluation.as_ref().and_then(|e|e.material_layer),"reconstruction_issues":self.evaluation.as_ref().map(|e|&e.reconstruction_issues),"presentation_ready":!self.refresh_texture && self.presented_generation == self.presentation.latest(),"display_limit":self.settings().preview_max_side,"error":self.error,"generation":self.session.worker.latest(),"rendered_generation":self.rendered_generation,"size":self.evaluation.as_ref().map(|r|[r.output.width,r.output.height])}),
                );
            }
            "diagnostics.get" => {
                return Ok(
                    json!({"revision":self.session.revision,"current":self.render_ready(),"reports":self.evaluation.as_ref().map(|e|&e.diagnostics)}),
                );
            }
            _ => {}
        }
        let expected = params["expected_revision"]
            .as_u64()
            .ok_or("Mutations and exports require expected_revision from project.get")?;
        if expected != self.session.revision {
            return Err(format!(
                "Project revision conflict: expected {expected}, current {}. Read project.get and reconcile before editing.",
                self.session.revision
            ));
        }
        let presentation_command = matches!(method, "input.send" | "view.set" | "viewport.capture");
        if self.session.document.asset.is_some() && !presentation_command {
            return Err(
                "This command edits tile projects. Use the asset command schema for this project."
                    .into(),
            );
        }
        if self.session.read_only && !presentation_command && method != "project.load" {
            return Err("Project is open read-only".into());
        }
        if method.starts_with("reconstruction.") {
            return self.reconstruction_mutation_api(method, &params, root);
        }
        let text = |key: &str| {
            params[key]
                .as_str()
                .ok_or_else(|| format!("Missing string field '{key}'"))
        };
        let id = || params["id"].as_u64().ok_or("Missing layer id".to_string());
        match method {
            "input.send" => {
                let events = params["events"]
                    .as_array()
                    .filter(|v| v.len() <= 64)
                    .ok_or("Input requires at most 64 events")?;
                let queued = if self.workspace.pending_input_revision == Some(expected) {
                    self.workspace.pending_input.len()
                } else {
                    0
                };
                if events.len() + queued > 128 {
                    return Err("Input queue is full".into());
                }
                let mut parsed = Vec::new();
                for event in events {
                    let point = || -> Result<eframe::egui::Pos2, String> {
                        let x = event["x"]
                            .as_f64()
                            .filter(|n| n.is_finite() && n.abs() <= 8192.)
                            .ok_or("Invalid pointer x")?;
                        let y = event["y"]
                            .as_f64()
                            .filter(|n| n.is_finite() && n.abs() <= 8192.)
                            .ok_or("Invalid pointer y")?;
                        Ok(eframe::egui::pos2(x as f32, y as f32))
                    };
                    let modifiers = eframe::egui::Modifiers {
                        shift: event["shift"].as_bool().unwrap_or(false),
                        ctrl: event["ctrl"].as_bool().unwrap_or(false),
                        command: event["ctrl"].as_bool().unwrap_or(false),
                        ..Default::default()
                    };
                    parsed.push(match event["type"].as_str() {
                        Some("text") => {
                            let object=event.as_object().ok_or("Text input must be an object")?;
                            if object.keys().any(|key| !matches!(key.as_str(),"type"|"text")) {return Err("Unexpected text input field".into());}
                            let text=event["text"].as_str().filter(|text|text.chars().count()<=128 && !text.chars().any(char::is_control)).ok_or("Text input requires at most 128 Unicode characters without control characters")?;
                            eframe::egui::Event::Text(text.into())
                        }
                        Some("contact") => eframe::egui::Event::Touch {
                            device_id: eframe::egui::TouchDeviceId(
                                event["device_id"]
                                    .as_u64()
                                    .ok_or("Contact requires unsigned device_id")?,
                            ),
                            id: eframe::egui::TouchId(
                                event["id"].as_u64().ok_or("Contact requires unsigned id")?,
                            ),
                            phase: match event["phase"].as_str() {
                                Some("start") => eframe::egui::TouchPhase::Start,
                                Some("move") => eframe::egui::TouchPhase::Move,
                                Some("end") => eframe::egui::TouchPhase::End,
                                Some("cancel") => eframe::egui::TouchPhase::Cancel,
                                _ => {
                                    return Err(
                                        "Contact phase must be start, move, end or cancel".into()
                                    );
                                }
                            },
                            pos: point()?,
                            force: match event.get("force") {
                                None | Some(Value::Null) => None,
                                Some(value) => Some(
                                    value
                                        .as_f64()
                                        .filter(|p| p.is_finite() && (0. ..=1.).contains(p))
                                        .ok_or("Contact force must be in [0,1] or null")?
                                        as f32,
                                ),
                            },
                        },
                        Some("move") => eframe::egui::Event::PointerMoved(point()?),
                        Some("button") => eframe::egui::Event::PointerButton {
                            pos: point()?,
                            button: match event["button"].as_str() {
                                Some("primary") => eframe::egui::PointerButton::Primary,
                                Some("secondary") => eframe::egui::PointerButton::Secondary,
                                Some("middle") => eframe::egui::PointerButton::Middle,
                                _ => return Err("Unknown pointer button".into()),
                            },
                            pressed: event["pressed"]
                                .as_bool()
                                .ok_or("Button requires pressed")?,
                            modifiers,
                        },
                        Some("scroll") => eframe::egui::Event::MouseWheel {
                            unit: eframe::egui::MouseWheelUnit::Point,
                            delta: eframe::egui::vec2(
                                0.,
                                event["delta"]
                                    .as_f64()
                                    .filter(|n| n.is_finite() && n.abs() <= 1000.)
                                    .ok_or("Invalid wheel delta")?
                                    as f32,
                            ),
                            modifiers,
                        },
                        _ => return Err("Unknown application input event".into()),
                    });
                }
                if self.workspace.pending_input_revision != Some(expected) {
                    self.workspace.pending_input.clear();
                }
                self.workspace.pending_input_revision = Some(expected);
                self.workspace.pending_input.extend(parsed);
                return Ok(json!({"queued":events.len()}));
            }

            "workspace.action" => {
                if let Some(choice) = params.get("add_effect") {
                    self.add_effect_at_selection(
                        choice.as_u64().filter(|n| *n < 7).ok_or("Unknown effect")? as usize,
                    )?;
                } else {
                    self.workspace_action(text("action")?)?;
                }
            }
            "material.import" => {
                let slot =
                    serde_json::from_value(params["slot"].clone()).map_err(|e| e.to_string())?;
                let path = bridge::resolve_path(root, text("path")?, true)?;
                self.import_preview_map(slot, &path)?;
            }
            "material.remove" => {
                let slot =
                    serde_json::from_value(params["slot"].clone()).map_err(|e| e.to_string())?;
                let before = self.session.document.clone();
                self.session.document.material.maps.remove(&slot);
                self.changed(before);
            }
            "viewport.capture" => {
                let path = bridge::resolve_path(root, text("path")?, false)?;
                if !self.render_ready() {
                    return Err("Wait for the current render before capturing the viewport".into());
                }
                self.screenshot_path = Some(path.clone());
                self.screenshot_requested = false;
                return Ok(json!({"revision":self.session.revision,"pending":true,"path":path}));
            }
            "source.import" => {
                let path = bridge::resolve_path(root, text("path")?, true)?;
                self.import_file(path)?;
            }
            "view.set" => {
                use super::workspace::{Target, ViewMode};
                let mut preview = self.workspace.preview.clone();
                if let Some(value) = params.get("shape") {
                    preview.shape =
                        serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                }
                for key in [
                    "yaw",
                    "pitch",
                    "distance",
                    "tiling",
                    "light_angle",
                    "exposure",
                    "roughness",
                    "metallic",
                    "normal_strength",
                    "height_strength",
                ] {
                    if let Some(value) = params.get(key) {
                        let value =
                            value.as_f64().ok_or("Expected a numeric preview value")? as f32;
                        match key {
                            "yaw" => preview.yaw = value,
                            "pitch" => preview.pitch = value,
                            "distance" => preview.distance = value,
                            "tiling" => preview.tiling = value,
                            "light_angle" => preview.light_angle = value,
                            "exposure" => preview.exposure = value,
                            "roughness" => preview.roughness = value,
                            "metallic" => preview.metallic = value,
                            "normal_strength" => preview.normal_strength = value,
                            "height_strength" => preview.height_strength = value,
                            _ => {}
                        }
                    }
                }
                if let Some(v) = params.get("unlit") {
                    preview.unlit = v.as_bool().ok_or("unlit must be boolean")?;
                }
                if let Some(v) = params.get("lighting") {
                    preview.light =
                        v.as_u64()
                            .filter(|v| *v < 3)
                            .ok_or("Unknown lighting preset")? as u32;
                }
                preview.validate()?;
                let mode = params
                    .get("mode")
                    .map(|v| match v.as_str() {
                        Some("split") => Ok(ViewMode::Split),
                        Some("texture") => Ok(ViewMode::Texture),
                        Some("material") => Ok(ViewMode::Material),
                        Some("compare") => Ok(ViewMode::Compare),
                        _ => Err("Unknown view mode"),
                    })
                    .transpose()?;
                let target = params
                    .get("target")
                    .map(|v| match v.as_str() {
                        Some("final") => Ok(Target::Final),
                        Some("original") => Ok(Target::Original),
                        Some("input") => Ok(Target::Input),
                        Some("layer") => Ok(Target::Layer),
                        _ => Err("Unknown 2D target"),
                    })
                    .transpose()?;
                let browser = params
                    .get("browser")
                    .map(|v| v.as_bool().ok_or("browser must be boolean"))
                    .transpose()?;
                let category = params
                    .get("category")
                    .map(|v| {
                        v.as_u64()
                            .filter(|n| *n <= 7)
                            .ok_or("Unknown browser category")
                    })
                    .transpose()?;
                let inspector = params
                    .get("inspector")
                    .map(|v| v.as_u64().filter(|n| *n <= 3).ok_or("Unknown inspector"))
                    .transpose()?;
                let pixel_exact = params
                    .get("pixel_exact")
                    .map(|v| v.as_bool().ok_or("pixel_exact must be boolean"))
                    .transpose()?;
                let channel = params
                    .get("channel")
                    .map(|v| {
                        if v.is_null() {
                            Ok(None)
                        } else {
                            serde_json::from_value::<crate::preview::MapSlot>(v.clone())
                                .map(Some)
                                .map_err(|e| e.to_string())
                        }
                    })
                    .transpose()?;
                let size = params
                    .get("window_size")
                    .map(|v| {
                        let v = v
                            .as_array()
                            .filter(|v| v.len() == 2)
                            .ok_or("window_size needs two numbers")?;
                        let w = v[0]
                            .as_f64()
                            .filter(|v| *v >= 1150. && *v <= 4096.)
                            .ok_or("Window width must be 1150–4096")?;
                        let h = v[1]
                            .as_f64()
                            .filter(|v| *v >= 760. && *v <= 2160.)
                            .ok_or("Window height must be 760–2160")?;
                        Ok::<_, String>([w as f32, h as f32])
                    })
                    .transpose()?;
                let repeat = params
                    .get("repeat")
                    .map(|v| v.as_u64().ok_or("repeat must be 1, 3 or 5"))
                    .transpose()?;
                if repeat.is_some_and(|v| ![1, 3, 5].contains(&v)) {
                    return Err("repeat must be 1, 3 or 5".into());
                }
                let mip = params
                    .get("mip")
                    .map(|v| v.as_u64().ok_or("mip must be 0–4"))
                    .transpose()?;
                if mip.is_some_and(|v| v > 4) {
                    return Err("mip must be 0–4".into());
                }
                let selected = params
                    .get("selected_layer")
                    .map(|v| v.as_u64().ok_or("Invalid selected layer"))
                    .transpose()?;
                if selected
                    .is_some_and(|id| !self.session.document.layers.iter().any(|l| l.id == id))
                {
                    return Err("Unknown selected layer".into());
                }
                let gray = params
                    .get("grayscale")
                    .map(|v| v.as_bool().ok_or("grayscale must be boolean"))
                    .transpose()?;
                let boundaries = params
                    .get("boundaries")
                    .map(|v| v.as_bool().ok_or("boundaries must be boolean"))
                    .transpose()?;
                let stage = params
                    .get("selected_output")
                    .map(|v| v.as_bool().ok_or("selected_output must be boolean"))
                    .transpose()?;
                if let Some(value) = repeat {
                    self.repeat = value as usize;
                }
                if let Some(value) = mip {
                    self.mip_level = value as usize;
                }
                if let Some(value) = gray {
                    self.gray = value;
                }
                if let Some(value) = boundaries {
                    self.boundaries = value;
                }
                if let Some(value) = stage {
                    self.selected_output = value;
                    self.workspace.target = if value { Target::Layer } else { Target::Final };
                }
                if let Some(value) = selected {
                    self.selected = Some(value);
                    self.parameter_layer = None;
                }
                self.workspace.preview = preview;
                if let Some(mode) = mode {
                    self.workspace.mode = mode;
                }
                if let Some(target) = target {
                    self.workspace.target = target;
                    self.selected_output = target == Target::Layer;
                }
                if let Some(browser) = browser {
                    self.workspace.browser = browser;
                }
                if let Some(category) = category {
                    self.workspace.category = category as usize;
                }
                if let Some(inspector) = inspector {
                    self.workspace.inspector = if inspector == 3 {
                        0
                    } else {
                        inspector as usize
                    };
                }
                if let Some(pixel_exact) = pixel_exact {
                    self.workspace.pixel_exact = pixel_exact;
                }
                if let Some(channel) = channel {
                    self.workspace.channel = channel;
                }
                if let Some(size) = size {
                    self.workspace.requested_size = Some(size);
                }
                self.refresh_texture = true;
            }
            "preset.apply" => self.apply_preset(text("id")?)?,
            "project.save" => {
                let path = bridge::resolve_path(root, text("path")?, false)?;
                Self::write_new(
                    &path,
                    &serde_json::to_vec_pretty(&self.session.document)
                        .map_err(|e| e.to_string())?,
                )?;
                self.workspace.project_path = Some(path.clone());
                self.workspace.saved = Some(self.session.document.clone());
                self.preferences_saved(&path);
                self.workspace.notice = format!("Saved {}", path.display());
                return Ok(json!({"revision":self.session.revision,"path":path}));
            }
            "project.load" => {
                let path = bridge::resolve_path(root, text("path")?, true)?;
                let mut doc = Document::from_json(
                    &std::fs::read_to_string(&path).map_err(|e| e.to_string())?,
                )?;
                doc.extensions.enabled.clear();
                let previous = self.session.document.clone();
                self.session.document = doc;
                self.selected = self.session.document.layers.last().map(|l| l.id);
                self.reset_reconstruction_runtime();
                self.evaluation = None;
                self.parameter_layer = None;
                self.extension_plugins.clear();
                self.changed(previous);
                self.dirty_at = Some(std::time::Instant::now());
                self.error = None;
                self.workspace.project_path = Some(path.clone());
                self.workspace.saved = Some(self.session.document.clone());
                self.preferences_document_opened(Some(&path));
            }
            "render.export" => {
                if !self.render_ready() {
                    return Err(
                        "Current stack is still evaluating or has an error; inspect render.status"
                            .into(),
                    );
                }
                let path = bridge::resolve_path(root, text("path")?, false)?;
                if path
                    .extension()
                    .is_none_or(|e| !e.eq_ignore_ascii_case("png"))
                {
                    return Err("Image exports require a .png destination".into());
                }
                let job_id =
                    self.start_image_export(path, params["gutter"].as_u64().unwrap_or(0) as usize)?;
                return Ok(json!({"revision":self.session.revision,"job_id":job_id}));
            }
            "recipe.export" => {
                let path = bridge::resolve_path(root, text("path")?, false)?;
                let job_id = self.start_recipe_export(path)?;
                return Ok(json!({"revision":self.session.revision,"job_id":job_id}));
            }
            "companion.replay" => {
                let input = bridge::resolve_path(root, text("input_path")?, true)?;
                let output = bridge::resolve_path(root, text("path")?, false)?;
                let kind =
                    serde_json::from_value(params["kind"].clone()).map_err(|e| e.to_string())?;
                let job_id = self.start_companion_export(
                    input,
                    output,
                    kind,
                    params["gutter"].as_u64().unwrap_or(0) as usize,
                )?;
                return Ok(json!({"revision":self.session.revision,"job_id":job_id}));
            }
            "layer.add" | "layer.update" | "layer.remove" | "layer.move" => {
                let previous = self.session.document.clone();
                let mut doc = self.session.document.clone();
                let mut selected = self.selected;
                match method {
                    "layer.add" => {
                        if doc.layers.len() >= 128 || doc.next_id >= u64::MAX - 1 {
                            return Err("Layer limit reached".into());
                        }
                        let mut operation: Operation =
                            serde_json::from_value(params["operation"].clone())
                                .map_err(|e| e.to_string())?;
                        normalize_new_reconstruction(&mut operation);
                        selected = Some(doc.add(text("name")?, operation)?);
                    }
                    "layer.remove" => {
                        doc.remove(id()?)?;
                        selected = doc.layers.last().map(|l| l.id);
                    }
                    "layer.move" => doc.move_layer(
                        id()?,
                        params["destination"]
                            .as_u64()
                            .ok_or("Missing zero-based destination")?
                            as usize,
                    )?,
                    _ => {
                        let id = id()?;
                        let layer = doc
                            .layers
                            .iter_mut()
                            .find(|l| l.id == id)
                            .ok_or("Unknown layer")?;
                        if params.get("name").is_some() {
                            layer.name = text("name")?.into();
                        }
                        if let Some(value) = params.get("enabled") {
                            layer.enabled = value.as_bool().ok_or("enabled must be boolean")?;
                        }
                        if let Some(value) = params.get("operation") {
                            let mut value = value.clone();
                            if value["type"] == "reconstruction" {
                                if let Operation::Reconstruction { state, sources, .. } =
                                    &layer.operation
                                {
                                    if value["state"]["summary"] == true {
                                        let b = state
                                            .as_ref()
                                            .ok_or("State summary must refer to this layer")?;
                                        if value["state"]["input_hash"] != b.input_hash
                                            || value["state"]["stack_hash"] != b.stack_hash
                                        {
                                            return Err(
                                                "State summary identity does not match this layer"
                                                    .into(),
                                            );
                                        }
                                        value["state"] = serde_json::to_value(state)
                                            .map_err(|e| e.to_string())?;
                                    }
                                    if let Some(maps) = value["sources"]["maps"].as_object_mut() {
                                        for (slot, asset) in maps {
                                            if asset.get("encoded_base64").is_none() {
                                                let slot = serde_json::from_value(Value::String(
                                                    slot.clone(),
                                                ))
                                                .map_err(|e| e.to_string())?;
                                                let existing = sources.maps.get(&slot).ok_or(
                                                    "Map summary must refer to this layer",
                                                )?;
                                                if asset["sha256"] != existing.sha256 {
                                                    return Err("Map summary identity does not match this layer".into());
                                                }
                                                *asset = serde_json::to_value(existing)
                                                    .map_err(|e| e.to_string())?;
                                            }
                                        }
                                    }
                                } else if value["state"]["summary"] == true {
                                    return Err("State summary must refer to this layer".into());
                                }
                            }
                            if value["type"] == "cuts"
                                && value["mask"].is_object()
                                && value["mask"].get("encoded_base64").is_none()
                            {
                                let Operation::Cuts {
                                    mask: Some(mask), ..
                                } = &layer.operation
                                else {
                                    return Err(
                                        "Mask summary must refer to this layer's existing mask"
                                            .into(),
                                    );
                                };
                                if value["mask"]["sha256"] != mask.sha256 {
                                    return Err(
                                        "Mask summary identity does not match this layer".into()
                                    );
                                }
                                value["mask"] =
                                    serde_json::to_value(mask).map_err(|e| e.to_string())?;
                            }
                            let mut operation: Operation =
                                serde_json::from_value(value).map_err(|e| e.to_string())?;
                            normalize_new_reconstruction(&mut operation);
                            if let Operation::Reconstruction {
                                settings, state, ..
                            } = &operation
                            {
                                crate::reconstruction::validate_settings(settings)?;
                                if state.as_ref().is_some_and(|b| &b.settings != settings) {
                                    return Err("Use reconstruction.settings to modify analyzed layer settings".into());
                                }
                            }
                            layer.operation = operation;
                        }
                    }
                }
                self.session.document = doc;
                self.selected = selected;
                if let Some(id) = selected
                    .filter(|id| self.session.document.reconstruction_settings(*id).is_some())
                {
                    self.select_reconstruction_layer(id)?;
                }
                self.parameter_layer = None;
                self.extension_plugins.clear();
                self.changed(previous);
                self.dirty_at = Some(std::time::Instant::now());
                self.error = None;
            }
            _ => return Err(format!("Unknown editor method {method}")),
        }
        Ok(json!({"revision":self.session.revision,"selected_layer":self.selected}))
    }
    pub(super) fn render_ready(&self) -> bool {
        if self.session.document.asset.is_some() {
            return self.session.asset_rendered_revision == Some(self.session.revision);
        }
        self.dirty_at.is_none()
            && (self.rendered_generation == self.session.worker.latest()
                || self.preferences.retention_only)
            && self.error.is_none()
            && self.evaluation.is_some()
    }
}

#[cfg(test)]
mod native_contact_tests {
    use super::*;
    #[test]
    fn text_input_is_bounded_unicode_and_atomically_validated() {
        let mut app = Workbench::demo().unwrap();
        let root = std::env::current_dir().unwrap();
        let revision = app.session.revision;
        app.handle_agent("input.send",json!({"expected_revision":revision,"events":[{"type":"text","text":"笔".repeat(128)}]}),&root).unwrap();
        assert!(
            matches!(&app.workspace.pending_input[0],eframe::egui::Event::Text(text) if text.chars().count()==128)
        );
        let before = app.workspace.pending_input.clone();
        for bad in [
            json!({"type":"text","text":"x".repeat(129)}),
            json!({"type":"text","text":"a\nb"}),
            json!({"type":"text","text":12}),
            json!({"type":"text","text":"valid","extra":true}),
        ] {
            assert!(app.handle_agent("input.send",json!({"expected_revision":revision,"events":[{"type":"text","text":"kept out"},bad]}),&root).is_err());
            assert_eq!(app.workspace.pending_input, before);
        }
    }
    #[test]
    fn acknowledged_input_is_pending_through_raw_hook_until_common_ui_consumption() {
        let mut app = Workbench::demo().unwrap();
        let root = std::env::current_dir().unwrap();
        let send = |app: &mut Workbench| {
            app.handle_agent(
                "input.send",
                json!({"expected_revision":app.session.revision,"events":[
            {"type":"contact","device_id":1,"id":7,"phase":"start","x":20,"y":30,"force":0.2},
            {"type":"contact","device_id":1,"id":7,"phase":"end","x":20,"y":30}]}),
                &root,
            )
            .unwrap()
        };
        let pending = |app: &mut Workbench| {
            app.handle_agent("view.get",json!({}),&root).unwrap()["asset"]["input"]["events_pending"].as_u64().unwrap()
        };
        send(&mut app);
        assert_eq!(pending(&mut app), 2, "an ack is not consumption");
        let ctx = eframe::egui::Context::default();
        let mut input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1400., 1000.),
            )),
            events: vec![eframe::egui::Event::PointerMoved(eframe::egui::pos2(
                1., 2.,
            ))],
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut app, &ctx, &mut input);
        assert_eq!(
            pending(&mut app),
            3,
            "raw events still await canvas/UI consumption"
        );
        send(&mut app);
        assert_eq!(
            pending(&mut app),
            5,
            "next-frame injected input is separate from the current raw stage"
        );
        let _ = ctx.run(input, |ctx| app.ui(ctx));
        assert_eq!(
            pending(&mut app),
            2,
            "tile UI clears only the consumed frame"
        );
        let mut next = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1400., 1000.),
            )),
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut app, &ctx, &mut next);
        assert_eq!(pending(&mut app), 2);
        let _ = ctx.run(next, |ctx| app.ui(ctx));
        assert_eq!(pending(&mut app), 0);
    }
    #[test]
    fn stale_queued_input_does_not_consume_new_revision_capacity_or_weaken_atomic_validation() {
        let mut app = Workbench::demo().unwrap();
        let root = std::env::current_dir().unwrap();
        let old = json!({"type":"contact","device_id":1,"id":7,"phase":"start","x":20,"y":30});
        for _ in 0..2 {
            app.handle_agent(
                "input.send",
                json!({"expected_revision":app.session.revision,"events":vec![old.clone();64]}),
                &root,
            )
            .unwrap();
        }
        let before = app.workspace.pending_input.clone();
        app.session
            .edit(app.session.revision, |doc| {
                doc.name = "External revision".into();
                Ok(())
            })
            .unwrap();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let fresh =
            json!({"type":"contact","device_id":2,"id":8,"phase":"move","x":20,"y":30,"force":0.5});
        assert!(
            app.handle_agent(
                "input.send",
                json!({"expected_revision":revision,"events":[fresh.clone(),{"type":"unknown"}]}),
                &root
            )
            .is_err()
        );
        assert_eq!(
            app.workspace.pending_input, before,
            "rejected whole batch leaves even stale input unchanged"
        );
        app.handle_agent(
            "input.send",
            json!({"expected_revision":revision,"events":vec![fresh;64]}),
            &root,
        )
        .unwrap();
        let ctx = eframe::egui::Context::default();
        let mut raw = eframe::egui::RawInput::default();
        eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
        assert_eq!(
            raw.events.len(),
            64,
            "only current-revision input occupies queue capacity"
        );
        assert!(raw.events.iter().all(|event| matches!(
            event,
            eframe::egui::Event::Touch {
                device_id: eframe::egui::TouchDeviceId(2),
                id: eframe::egui::TouchId(8),
                ..
            }
        )));
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
    }
    #[test]
    fn contact_injection_validates_entire_batch_and_preserves_zero_force() {
        let mut app = Workbench::demo().unwrap();
        let root = std::env::current_dir().unwrap();
        let revision = app.session.revision;
        let event = json!({"type":"contact","device_id":1,"id":7,"phase":"start","x":20,"y":30,"force":0.0});
        let result = app
            .handle_agent(
                "input.send",
                json!({"expected_revision":revision,"events":[event.clone()]}),
                &root,
            )
            .unwrap();
        assert_eq!(result["queued"], 1);
        assert!(matches!(
            app.workspace.pending_input.as_slice(),
            [eframe::egui::Event::Touch {
                force: Some(0.0),
                phase: eframe::egui::TouchPhase::Start,
                ..
            }]
        ));
        let before = app.workspace.pending_input.clone();
        for field in [
            json!({"force":1.1}),
            json!({"force":"0.5"}),
            json!({"device_id":-1}),
            json!({"id":-1}),
            json!({"phase":"hover"}),
        ] {
            let mut invalid = event.clone();
            invalid
                .as_object_mut()
                .unwrap()
                .extend(field.as_object().unwrap().clone());
            assert!(
                app.handle_agent(
                    "input.send",
                    json!({"expected_revision":revision,"events":[event.clone(),invalid]}),
                    &root
                )
                .is_err()
            );
            assert_eq!(app.workspace.pending_input, before);
            assert_eq!(app.session.revision, revision);
        }
    }

    #[test]
    fn contact_queue_is_bounded_atomic_and_drains_once_in_order() {
        let mut app = Workbench::demo().unwrap();
        let root = std::env::current_dir().unwrap();
        let revision = app.session.revision;
        let event = json!({"type":"contact","device_id":1,"id":7,"phase":"move","x":20,"y":30,"force":null});
        assert!(
            app.handle_agent(
                "input.send",
                json!({"expected_revision":revision,"events":vec![event.clone();65]}),
                &root
            )
            .is_err()
        );
        assert!(app.workspace.pending_input.is_empty());
        for _ in 0..2 {
            app.handle_agent(
                "input.send",
                json!({"expected_revision":revision,"events":vec![event.clone();64]}),
                &root,
            )
            .unwrap();
        }
        assert!(
            app.handle_agent(
                "input.send",
                json!({"expected_revision":revision,"events":[event]}),
                &root
            )
            .is_err()
        );
        assert_eq!(app.workspace.pending_input.len(), 128);
        let context = eframe::egui::Context::default();
        let mut input = eframe::egui::RawInput {
            events: vec![eframe::egui::Event::PointerMoved(eframe::egui::pos2(
                1., 2.,
            ))],
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut app, &context, &mut input);
        assert_eq!(input.events.len(), 129);
        assert!(matches!(
            input.events[0],
            eframe::egui::Event::PointerMoved(_)
        ));
        assert!(
            input.events[1..]
                .iter()
                .all(|event| matches!(event, eframe::egui::Event::Touch { force: None, .. }))
        );
        assert!(app.workspace.pending_input.is_empty());
        let mut next = eframe::egui::RawInput::default();
        eframe::App::raw_input_hook(&mut app, &context, &mut next);
        assert!(next.events.is_empty());
        assert_eq!(app.session.revision, revision);
    }
}
