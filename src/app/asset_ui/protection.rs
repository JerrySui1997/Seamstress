use super::*;

impl Workbench {
    pub(super) fn quick_mask_controls(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        layer: u64,
    ) {
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        let mut settings = tool.quick_mask.clone();
        let section = egui::CollapsingHeader::new("Quick mask").default_open(true).show(ui,|ui| {
            let enabled = ui.checkbox(&mut settings.enabled,"Use quick mask");
            self.workspace.regions.insert("asset-quick-mask-enabled".into(),enabled.rect);
            let selected = settings.selection.and_then(|id|project.selections.iter().find(|s|s.id==id));
            let choice = egui::ComboBox::from_id_salt("quick-mask-selection")
                .selected_text(selected.map_or(if settings.selection.is_some(){"Selection unavailable"}else{"All faces"},|s|s.name.as_str()))
                .show_ui(ui,|ui| {
                    let response=ui.selectable_value(&mut settings.selection,None,"All faces");
                    self.workspace.regions.insert("asset-quick-mask-all-faces".into(),response.rect);
                    for selection in &project.selections {
                        let response=ui.selectable_value(&mut settings.selection,Some(selection.id),&selection.name);
                        self.workspace.regions.insert(format!("asset-quick-mask-selection-{}",selection.id),response.rect);
                    }
                });
            self.workspace.regions.insert("asset-quick-mask-selection".into(),choice.response.rect);
            let name = settings.image.as_ref().and_then(|key|project.resources.get(key)).map(|r|r.name.as_str());
            ui.label("Mask image (red channel)");
            let image = egui::ComboBox::from_id_salt("quick-mask-image").selected_text(name.unwrap_or("No image"))
                .show_ui(ui,|ui| {
                    ui.selectable_value(&mut settings.image,None,"No image");
                    for (key,resource) in &project.resources {
                        if resource.bytes.starts_with(b"TWSAMP01") {continue;}
                        let response=ui.selectable_value(&mut settings.image,Some(key.clone()),&resource.name);
                        self.workspace.regions.insert(format!("asset-quick-mask-image-{key}"),response.rect);
                    }
                });
            self.workspace.regions.insert("asset-quick-mask-image".into(),image.response.rect);
            let invert=ui.checkbox(&mut settings.inverted,"Invert quick mask");
            self.workspace.regions.insert("asset-quick-mask-inverted".into(),invert.rect);
            let clear=ui.button("Clear quick mask");
            self.workspace.regions.insert("asset-quick-mask-clear".into(),clear.rect);
            if clear.clicked(){settings.enabled=false;settings.selection=None;settings.image=None;settings.inverted=false;}
            ui.small("Protects new marks only. White allows painting; black protects. Clearing keeps earlier marks and the layer mask.");
            if let Err(error)=settings.validate(project){ui.colored_label(Color32::YELLOW,error);}
        });
        self.workspace.regions.insert(
            "asset-quick-mask-section".into(),
            section.header_response.rect,
        );
        if settings != tool.quick_mask {
            self.cancel_drawing_for_brush_change();
            if let Err(error) =
                self.session
                    .update_quick_mask(tool.binding, tool.tool_generation, settings)
            {
                self.workspace.notice = error;
            }
        }
    }
    pub(super) fn geometry_exclusion_controls(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        layer: u64,
    ) {
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        let mut settings = tool.quick_mask.clone();
        let was_hidden = self
            .asset_ui
            .view
            .as_ref()
            .is_some_and(|v| !v.hidden_parts.is_empty() || !v.hidden_faces.is_empty());
        let mut hide = was_hidden;
        let section = egui::CollapsingHeader::new("Geometry exclusion").show(ui,|ui| {
            let parts=egui::ComboBox::from_id_salt("excluded-parts").selected_text(format!("Excluded parts: {}",settings.excluded_parts.len()))
                .show_ui(ui,|ui| {
                    let row=ui.text_style_height(&egui::TextStyle::Body)+ui.spacing().item_spacing.y;
                    egui::ScrollArea::vertical().max_height(200.).show_rows(ui,row,project.mesh.parts.len(),|ui,range| {
                        for index in range {
                            let mut excluded=settings.excluded_parts.binary_search(&(index as u32)).is_ok();
                            let response=ui.add_enabled(excluded||settings.excluded_parts.len()<4096,
                                egui::Checkbox::new(&mut excluded,&project.mesh.parts[index]));
                            self.workspace.regions.insert(format!("asset-exclusion-part-{index}"),response.rect);
                            if response.changed(){
                                if excluded{settings.excluded_parts.push(index as u32);settings.excluded_parts.sort_unstable();}
                                else{settings.excluded_parts.retain(|&id|id!=index as u32);}
                            }
                        }
                    });
                });
            self.workspace.regions.insert("asset-exclusion-parts".into(),parts.response.rect);
            let name=settings.excluded_selection.and_then(|id|project.selections.iter().find(|s|s.id==id));
            let selected=egui::ComboBox::from_id_salt("excluded-selection").selected_text(name.map_or("No excluded selection",|s|s.name.as_str()))
                .show_ui(ui,|ui| {
                    ui.selectable_value(&mut settings.excluded_selection,None,"No excluded selection");
                    for selection in &project.selections {
                        let response=ui.selectable_value(&mut settings.excluded_selection,Some(selection.id),&selection.name);
                        self.workspace.regions.insert(format!("asset-exclusion-selection-{}",selection.id),response.rect);
                    }
                });
            self.workspace.regions.insert("asset-exclusion-selection".into(),selected.response.rect);
            let hidden=ui.checkbox(&mut hide,"Hide excluded geometry");
            self.workspace.regions.insert("asset-exclusion-hide".into(),hidden.rect);
            let restore=ui.button("Restore geometry");
            self.workspace.regions.insert("asset-exclusion-restore".into(),restore.rect);
            if restore.clicked(){settings.excluded_parts.clear();settings.excluded_selection=None;hide=false;}
            ui.small("Exclusions protect future marks. Hiding changes the view and picking; exports keep the complete mesh.");
            ui.small("For more than 4096 hidden faces, exclude their part instead.");
        });
        self.workspace.regions.insert(
            "asset-exclusion-section".into(),
            section.header_response.rect,
        );
        let changed = settings != tool.quick_mask;
        if changed || hide != was_hidden {
            self.cancel_drawing_for_brush_change();
            if changed
                && let Err(error) = self.session.update_quick_mask(
                    tool.binding,
                    tool.tool_generation,
                    settings.clone(),
                )
            {
                self.workspace.notice = error;
                return;
            }
            let faces = settings
                .excluded_selection
                .and_then(|id| project.selections.iter().find(|s| s.id == id));
            if hide && faces.is_some_and(|s| s.triangles.len() > 4096) {
                self.workspace.notice="Selection excluded from painting. To hide more than 4096 faces, exclude a part instead.".into();
                return;
            }
            if let Some(view) = &mut self.asset_ui.view {
                view.hidden_parts = if hide {
                    settings.excluded_parts
                } else {
                    Vec::new()
                };
                view.hidden_faces = if hide {
                    faces.map(|s| s.triangles.clone()).unwrap_or_default()
                } else {
                    Vec::new()
                };
                view.hidden_faces.sort_unstable();
                view.hidden_faces.dedup();
            }
        }
    }
}
