//! Selected-layer resource actions use the existing shared preparation worker.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::app) enum ResourceResult {
    Images,
    Replacements,
    Uses,
    Check,
    Edit,
}

#[derive(Default)]
pub(super) struct ResourceDraft {
    binding: Option<(u64, u64, u64)>,
    revision: Option<u64>,
    images: Option<Value>,
    replacements: Option<Value>,
    uses: Option<Value>,
    checks: Option<Value>,
    selected: Option<String>,
    replacement: Option<String>,
    source_path: String,
    preparing: Option<String>,
}
impl ResourceDraft {
    #[cfg(test)]
    pub(super) fn pending_fixture(request: Option<&str>) -> Self {
        Self {
            preparing: request.map(str::to_owned),
            ..Default::default()
        }
    }

    pub(super) fn summary(&self) -> Value {
        json!({"selected_resource":self.selected,"source_path":self.source_path,
            "image_total":self.images.as_ref().map(|page|page["total"].clone()),
            "use_count":self.uses.as_ref().map(|page|page["total_uses"].clone()),
            "checked_revision":self.checks.as_ref().and_then(|checks|checks["revision"].as_u64()),
            "source_states":self.checks.as_ref().map(|checks|checks["sources"].as_array().into_iter()
                .flatten().map(|source|source["state"].clone()).collect::<Vec<_>>()).unwrap_or_default(),
            "preparing":self.preparing.is_some()})
    }
    fn reconcile(&mut self, epoch: u64, revision: u64, set: u64, layer: u64) {
        if self.binding != Some((epoch, set, layer)) {
            *self = Self {
                binding: Some((epoch, set, layer)),
                revision: Some(revision),
                ..Default::default()
            };
        } else if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.images = None;
            self.replacements = None;
            self.uses = None;
            self.checks = None;
        }
    }
    pub(super) fn accept(&mut self, kind: ResourceResult, value: &Value) {
        self.preparing = None;
        self.revision = value["revision"].as_u64();
        match kind {
            ResourceResult::Images => {
                let available = value["images"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                if !available
                    .iter()
                    .any(|image| image["resource"].as_str() == self.selected.as_deref())
                {
                    self.selected = available
                        .first()
                        .and_then(|image| image["resource"].as_str())
                        .map(str::to_owned);
                    self.uses = None;
                    self.checks = None;
                }
                self.images = Some(value.clone());
            }
            ResourceResult::Replacements => {
                self.replacement =
                    value["images"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find_map(|image| {
                            image["resource"]
                                .as_str()
                                .filter(|key| Some(*key) != self.selected.as_deref())
                                .map(str::to_owned)
                        });
                self.replacements = Some(value.clone());
            }
            ResourceResult::Uses => self.uses = Some(value.clone()),
            ResourceResult::Check => self.checks = Some(value.clone()),
            ResourceResult::Edit => {
                if let Some(key) = value["resource"].as_str() {
                    self.selected = Some(key.into());
                }
                self.images = None;
                self.replacements = None;
                self.uses = None;
                self.checks = None;
            }
        }
    }
}

impl Workbench {
    fn resource_request(&mut self, method: &str, params: Value, kind: ResourceResult) {
        let root = self
            .bridge
            .as_ref()
            .map(|bridge| bridge.session.workspace.clone())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        match self.defer_native_asset_completion(
            method,
            params,
            root,
            stabilized::CommandCompletion::Resource(kind),
        ) {
            Ok(()) => {
                if self.asset_ui.pending_command.is_some() {
                    self.asset_ui.resources.preparing =
                        Some(format!("native-layer-{}", self.asset_ui.next_command_id));
                }
            }
            Err(error) => self.workspace.notice = error,
        }
    }

    pub(super) fn resource_pending_controls(&mut self, ui: &mut egui::Ui, request: &str) -> bool {
        if self.asset_ui.resources.preparing.as_deref() != Some(request) {
            return false;
        }
        let button = ui.button("Cancel image action");
        self.workspace
            .regions
            .insert("asset-resource-cancel".into(), button.rect);
        if button.clicked() {
            let root = std::env::current_dir().unwrap_or_default();
            match self.session.command("paint.preparation.cancel",
                json!({"expected_revision":self.session.revision,"session_id":self.session.session_id,
                    "target_request_id":request}), &root) {
                Ok(_) => self.workspace.notice = "Image action cancellation requested; waiting for the worker.".into(),
                Err(error) => self.workspace.notice = error,
            }
        }
        true
    }

    pub(super) fn resource_controls(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        layer: u64,
    ) {
        self.asset_ui.resources.reconcile(
            self.session.brush_document_epoch(),
            self.session.revision,
            set,
            layer,
        );
        if self.asset_ui.pending_command.is_none() {
            self.asset_ui.resources.preparing = None;
        }
        let section = egui::CollapsingHeader::new("Image resources").default_open(false).show(ui,|ui| {
            ui.label("Inspect images used by this layer, then update recorded uses across the project.");
            let inspect = ui.button("Inspect layer images");
            self.workspace.regions.insert("asset-resource-inspect".into(),inspect.rect);
            if inspect.clicked() {
                self.resource_request("asset.resource.list",
                    json!({"texture_set_id":set,"layer_id":layer,"limit":64}),ResourceResult::Images);
                return;
            }
            let Some(page) = self.asset_ui.resources.images.clone() else { return; };
            let images = page["images"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            if images.is_empty() { ui.label("This layer has no recorded image inputs."); }
            let selected_before = self.asset_ui.resources.selected.clone();
            let selected_name = images.iter().find(|image|
                image["resource"].as_str() == self.asset_ui.resources.selected.as_deref())
                .and_then(|image|image["name"].as_str()).unwrap_or("Choose image");
            let combo = egui::ComboBox::from_id_salt("resource-image").selected_text(selected_name).show_ui(ui,|ui| {
                for (index,image) in images.iter().enumerate() {
                    let key = image["resource"].as_str().unwrap_or_default();
                    let name = image["name"].as_str().unwrap_or("Image");
                    ui.selectable_value(&mut self.asset_ui.resources.selected,Some(key.into()),
                        format!("{}. {} ({} uses in layer)",index+1,name,image["uses"]));
                }
            });
            self.workspace.regions.insert("asset-resource-image".into(),combo.response.rect);
            if selected_before != self.asset_ui.resources.selected {
                self.asset_ui.resources.uses = None;
                self.asset_ui.resources.checks = None;
                self.asset_ui.resources.replacements = None;
            }
            ui.horizontal(|ui| {
                let offset = page["offset"].as_u64().unwrap_or(0);
                if ui.add_enabled(offset>0,egui::Button::new("Previous images")).clicked() {
                    self.resource_request("asset.resource.list",json!({"texture_set_id":set,"layer_id":layer,
                        "offset":offset.saturating_sub(64),"limit":64}),ResourceResult::Images);
                }
                if ui.add_enabled(page["next_offset"].is_u64(),egui::Button::new("More images")).clicked() {
                    self.resource_request("asset.resource.list",json!({"texture_set_id":set,"layer_id":layer,
                        "offset":page["next_offset"],"limit":64}),ResourceResult::Images);
                }
            });
            let Some(key) = self.asset_ui.resources.selected.clone() else { return; };
            let Some(image) = project.resources.get(&key) else { return; };
            ui.horizontal(|ui| {
                let button = ui.button("Where is this used?");
                self.workspace.regions.insert("asset-resource-uses".into(),button.rect);
                if button.clicked() {
                    self.resource_request("asset.resource.uses",json!({"resource":key,"limit":64}),ResourceResult::Uses);
                }
                let button = ui.button("Check sources");
                self.workspace.regions.insert("asset-resource-check".into(),button.rect);
                if button.clicked() {
                    self.resource_request("asset.resource.source.check",json!({"resource":key}),ResourceResult::Check);
                }
            });
            if let Some(uses) = self.asset_ui.resources.uses.clone() {
                ui.label(format!("{} recorded uses across this project.",uses["total_uses"]));
                for usage in uses["uses"].as_array().into_iter().flatten() {
                    let set_id = usage["texture_set_id"].as_u64().unwrap_or(0);
                    let layer_id = usage["layer_id"].as_u64().unwrap_or(0);
                    if let (Ok(set),Ok(layer)) = (project.texture_set(set_id),project.layer(set_id,layer_id)) {
                        let location = match usage["target"]["kind"].as_str() {
                            Some("projection") => "projection image",
                            Some("paint_base") => "converted Paint source (fixed)",
                            Some("mask_image") => "mask image",
                            Some("stroke_alpha") => "brush alpha",
                            Some("stroke_projection") => "paint projection",
                            Some("stroke_stencil") => "paint stencil",
                            _ => "image",
                        };
                        ui.label(format!("{} / {}: {location}",set.name,layer.name));
                    }
                }
                ui.horizontal(|ui| {
                    let offset=uses["offset"].as_u64().unwrap_or(0);
                    if ui.add_enabled(offset>0,egui::Button::new("Previous uses")).clicked() {
                        self.resource_request("asset.resource.uses",json!({"resource":key,
                            "offset":offset.saturating_sub(64),"limit":64}),ResourceResult::Uses);
                    }
                    if ui.add_enabled(uses["next_offset"].is_u64(),egui::Button::new("More uses")).clicked() {
                        self.resource_request("asset.resource.uses",json!({"resource":key,
                            "offset":uses["next_offset"],"limit":64}),ResourceResult::Uses);
                    }
                });
            }
            ui.separator();
            ui.label("Track a source file in this workspace");
            let field=ui.text_edit_singleline(&mut self.asset_ui.resources.source_path);
            self.workspace.regions.insert("asset-resource-source-path".into(),field.rect);
            ui.horizontal(|ui| {
                if ui.button("Choose source file…").clicked()
                    && let Some(path)=rfd::FileDialog::new().add_filter("Images",&["png","tga","tif","tiff","jpg","jpeg"]).pick_file() {
                    let root=self.bridge.as_ref().map(|bridge|bridge.session.workspace.clone())
                        .unwrap_or_else(||std::env::current_dir().unwrap_or_default());
                    match root.canonicalize().ok().and_then(|root|path.canonicalize().ok()
                        .and_then(|path|path.strip_prefix(root).ok().map(|relative|relative.to_string_lossy().replace('\\',"/")))) {
                        Some(relative)=>self.asset_ui.resources.source_path=relative,
                        None=>self.workspace.notice="Choose an image inside the active workspace.".into(),
                    }
                }
                let button=ui.add_enabled(!self.asset_ui.resources.source_path.trim().is_empty(),
                    egui::Button::new("Track file"));
                self.workspace.regions.insert("asset-resource-track".into(),button.rect);
                if button.clicked() {
                    self.resource_request("asset.resource.source.track",json!({"resource":key,
                        "source":{"kind":"workspace","path":self.asset_ui.resources.source_path}}),ResourceResult::Edit);
                }
            });
            if let Some(id)=image.provenance.as_deref().and_then(|value|value.strip_prefix("library:"))
                && ui.button("Track library source").clicked() {
                self.resource_request("asset.resource.source.track",json!({"resource":key,
                    "source":{"kind":"library","id":id}}),ResourceResult::Edit);
            }
            ui.small("Tracking requires matching image bytes. Missing sources never prevent embedded replay.");
            if let Some(checks)=self.asset_ui.resources.checks.clone() {
                if checks["sources"].as_array().is_some_and(Vec::is_empty) {
                    ui.label("No tracked sources. Track the original image file first.");
                }
                for source in checks["sources"].as_array().into_iter().flatten() {
                    let label=source["source"]["path"].as_str().or(source["source"]["id"].as_str()).unwrap_or("Image source");
                    let state=source["state"].as_str().unwrap_or("unavailable");
                    ui.label(format!("{label}: {state}"));
                    if let Some(message)=source["message"].as_str() { ui.small(message); }
                    ui.push_id(source["source_id"].as_str().unwrap_or_default(),|ui| {
                        let update=ui.add_enabled(state=="changed",egui::Button::new("Update all recorded uses"));
                        self.workspace.regions.insert("asset-resource-update".into(),update.rect);
                        if update.clicked() {
                            self.resource_request("asset.resource.source.update",json!({"resource":key,
                                "source_id":source["source_id"],"expected_source_sha256":source["observed_sha256"]}),ResourceResult::Edit);
                        }
                        if ui.button("Stop tracking").clicked() {
                            self.resource_request("asset.resource.source.remove",json!({"resource":key,
                                "source_id":source["source_id"]}),ResourceResult::Edit);
                        }
                    });
                }
            }
            ui.separator();
            let browse=ui.button("Choose an embedded replacement");
            self.workspace.regions.insert("asset-resource-replacements".into(),browse.rect);
            if browse.clicked() {
                self.resource_request("asset.resource.list",json!({"limit":64}),ResourceResult::Replacements);
            }
            if let Some(page)=self.asset_ui.resources.replacements.clone() {
                let images=page["images"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                let name=images.iter().find(|image|image["resource"].as_str()==self.asset_ui.resources.replacement.as_deref())
                    .and_then(|image|image["name"].as_str()).unwrap_or("Choose replacement");
                let combo=egui::ComboBox::from_id_salt("resource-replacement").selected_text(name).show_ui(ui,|ui| {
                    for (index,image) in images.iter().enumerate() {
                        if image["resource"]==key { continue; }
                        ui.selectable_value(&mut self.asset_ui.resources.replacement,
                            image["resource"].as_str().map(str::to_owned),
                            format!("{}. {}",index+1,image["name"].as_str().unwrap_or("Image")));
                    }
                });
                self.workspace.regions.insert("asset-resource-replacement".into(),combo.response.rect);
                ui.horizontal(|ui| {
                    let offset=page["offset"].as_u64().unwrap_or(0);
                    if ui.add_enabled(offset>0,egui::Button::new("Previous replacements")).clicked() {
                        self.resource_request("asset.resource.list",json!({"offset":offset.saturating_sub(64),"limit":64}),ResourceResult::Replacements);
                    }
                    if ui.add_enabled(page["next_offset"].is_u64(),egui::Button::new("More replacements")).clicked() {
                        self.resource_request("asset.resource.list",json!({"offset":page["next_offset"],"limit":64}),ResourceResult::Replacements);
                    }
                });
                let button=ui.add_enabled(self.asset_ui.resources.replacement.is_some(),egui::Button::new("Replace all recorded uses"));
                self.workspace.regions.insert("asset-resource-replace".into(),button.rect);
                if button.clicked() {
                    self.resource_request("asset.resource.replace",json!({"resource":key,
                        "replacement":self.asset_ui.resources.replacement}),ResourceResult::Edit);
                }
            }
            ui.small("Updates change saved layer/mask/stroke images in one undo. Next-stroke tool images remain independent.");
        });
        self.workspace.regions.insert(
            "asset-resource-section".into(),
            section.header_response.rect,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_drafts_reject_stale_checks_and_preserve_unapplied_source_text() {
        let mut draft = ResourceDraft::default();
        draft.reconcile(1, 2, 3, 4);
        draft.source_path = "textures/authored.png".into();
        draft.accept(
            ResourceResult::Check,
            &json!({"revision":2,"sources":[{"state":"changed"}]}),
        );
        draft.reconcile(1, 3, 3, 4);
        assert!(draft.checks.is_none());
        assert_eq!(draft.source_path, "textures/authored.png");
        draft.reconcile(1, 3, 3, 5);
        assert!(draft.source_path.is_empty());
    }
    #[test]
    fn an_edit_invalidates_cached_uses_sources_and_replacement_intent() {
        let mut draft = ResourceDraft::default();
        draft.accept(
            ResourceResult::Images,
            &json!({"revision":1,"images":[{"resource":"old"}]}),
        );
        draft.accept(ResourceResult::Uses, &json!({"revision":1,"uses":[]}));
        draft.accept(ResourceResult::Check, &json!({"revision":1,"sources":[]}));
        draft.accept(
            ResourceResult::Edit,
            &json!({"revision":2,"resource":"new"}),
        );
        assert_eq!(draft.selected.as_deref(), Some("new"));
        assert!(draft.images.is_none() && draft.uses.is_none() && draft.checks.is_none());
    }
}
