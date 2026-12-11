//! Export job configuration; never authored material state.
mod template_ui;
use super::*;
use crate::asset::{
    AssetProject,
    export::{ExportOptions, ExportSelection, OutputMap, SetOverride},
};

pub(super) struct ExportDialog {
    mesh_hash: String,
    selection: ExportSelection,
    bit_depth: u8,
    preset: String,
    destination: String,
    template_index: usize,
    template_notice: String,
}

impl ExportDialog {
    pub(super) fn new(project: &AssetProject, bit_depth: u8) -> Self {
        Self {
            mesh_hash: project.mesh.sha256.clone(),
            bit_depth,
            preset: "standard".into(),
            destination: String::new(),
            template_index: 0,
            template_notice: String::new(),
            selection: ExportSelection {
                texture_sets: Some(project.texture_sets.iter().map(|s| s.id).collect()),
                maps: Some(
                    OutputMap::ALL
                        .into_iter()
                        .map(|m| m.key().to_string())
                        .collect(),
                ),
                set_overrides: vec![],
                ..ExportSelection::default()
            },
        }
    }

    pub(super) fn request(&self) -> Value {
        let mut params =
            serde_json::to_value(&self.selection).expect("export selection is serializable");
        params["preset"] = json!(self.preset);
        params["bit_depth"] = json!(self.bit_depth);
        params
    }
}

fn map_controls(
    ui: &mut egui::Ui,
    maps: &mut Vec<String>,
    definitions: &[crate::asset::export::template::OutputDefinition],
    prefix: &str,
    regions: &mut BTreeMap<String, egui::Rect>,
) {
    ui.horizontal_wrapped(|ui| {
        for output in definitions {
            let mut enabled = maps.contains(&output.id);
            let response = ui.checkbox(
                &mut enabled,
                if output.label.is_empty() {
                    &output.id
                } else {
                    &output.label
                },
            );
            regions.insert(format!("{prefix}-{}", output.id), response.rect);
            if response.changed() {
                maps.retain(|key| key != &output.id);
                if enabled {
                    maps.push(output.id.clone());
                }
            }
        }
    });
}

fn precision(
    ui: &mut egui::Ui,
    bits: &mut u8,
    prefix: &str,
    regions: &mut BTreeMap<String, egui::Rect>,
) {
    ui.horizontal(|ui| {
        for value in [8, 16] {
            let response = ui.selectable_value(bits, value, format!("{value}-bit"));
            regions.insert(format!("{prefix}-{value}"), response.rect);
        }
    });
}

impl Workbench {
    pub(super) fn asset_export_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.asset_ui.export_dialog.take() else {
            return;
        };
        let Some(project) = self.session.document.asset.clone() else {
            return;
        };
        if draft.mesh_hash != project.mesh.sha256 {
            return;
        }
        let mut open = true;
        let mut export = false;
        let mut template_action = None;
        egui::Window::new("Export texture sets").id(egui::Id::new("asset-export-options"))
            .open(&mut open).default_width(680.).max_height((ctx.content_rect().height()-32.).max(240.)).vscroll(true).resizable(true).show(ctx, |ui| {
            self.workspace.regions.insert("asset-export-options-viewport".into(),ui.clip_rect());
            ui.label("Choose the textures to deliver. Authored sizes and materials stay unchanged.");
            ui.horizontal(|ui| {
                ui.label("Delivery");
                egui::ComboBox::from_id_salt("export-preset").selected_text(match draft.preset.as_str() {
                    "unity_urp_lit" => "Unity URP Lit", "unity_urp_unlit" => "Unity URP Unlit", _ => "Standard maps"
                }).show_ui(ui, |ui| {
                    for (key, label) in [("standard", "Standard maps"), ("unity_urp_lit", "Unity URP Lit"),
                        ("unity_urp_unlit", "Unity URP Unlit")] {
                        ui.selectable_value(&mut draft.preset, key.into(), label);
                    }
                });
                ui.label("Default precision");
                precision(ui, &mut draft.bit_depth, "asset-export-default-bits", &mut self.workspace.regions);
            });
            ui.horizontal_wrapped(|ui| {
                use crate::asset::export::template::OutputFormat;
                ui.label("Image format");
                let before=draft.selection.format;
                let combo=egui::ComboBox::from_id_salt("export-image-format").selected_text(format!("{:?}",before)).show_ui(ui,|ui| {
                    for (format,label) in [(OutputFormat::Png,"PNG"),(OutputFormat::Tga,"TGA (8-bit)"),(OutputFormat::Tiff,"TIFF"),(OutputFormat::Jpeg,"JPEG (lossy)"),(OutputFormat::Psd,"PSD map layers")] {
                        let r=ui.selectable_value(&mut draft.selection.format,format,label);
                        self.workspace.regions.insert(format!("asset-export-format-{}",format.extension()),r.rect);
                    }
                });self.workspace.regions.insert("asset-export-format".into(),combo.response.rect);
                if before!=draft.selection.format {
                    if draft.selection.format==OutputFormat::Psd {draft.preset="standard".into();draft.bit_depth=16;}
                    if matches!(draft.selection.format,OutputFormat::Tga|OutputFormat::Jpeg){draft.bit_depth=8;}
                }
                if draft.selection.format==OutputFormat::Jpeg {ui.label("Quality");let r=ui.add(egui::Slider::new(&mut draft.selection.jpeg_quality,1..=100));self.workspace.regions.insert("asset-export-jpeg-quality".into(),r.rect);}
            });
            ui.horizontal_wrapped(|ui| {
                use crate::asset::export::padding::PaddingMode;
                ui.label("UV padding");
                let combo=egui::ComboBox::from_id_salt("export-padding").selected_text(match draft.selection.padding.mode {PaddingMode::Disabled=>"Disabled",PaddingMode::Dilate=>"Dilate borders",PaddingMode::Infinite=>"Fill outside UVs"}).show_ui(ui,|ui| {
                    for (mode,label,key) in [(PaddingMode::Disabled,"Disabled","disabled"),(PaddingMode::Dilate,"Dilate borders","dilate"),(PaddingMode::Infinite,"Fill outside UVs","infinite")] {
                        let r=ui.selectable_value(&mut draft.selection.padding.mode,mode,label);self.workspace.regions.insert(format!("asset-export-padding-{key}"),r.rect);
                    }
                });self.workspace.regions.insert("asset-export-padding".into(),combo.response.rect);
                if draft.selection.padding.mode==PaddingMode::Dilate {ui.label("Width (px)");let r=ui.add(egui::DragValue::new(&mut draft.selection.padding.width).range(0..=8192));self.workspace.regions.insert("asset-export-padding-width".into(),r.rect);}
            });
            template_action=template_ui::controls(ui,&mut draft,&mut self.workspace.regions);
            if !draft.template_notice.is_empty(){ui.label(&draft.template_notice);}
            let definitions=draft.selection.template.clone().unwrap_or_default().outputs;
            ui.strong("Output maps");
            map_controls(ui,draft.selection.maps.as_mut().unwrap(),&definitions,"asset-export-map",&mut self.workspace.regions);
            ui.separator();
            ui.strong("Texture sets");
            // The window already scrolls. Keep one scroll surface so set
            // overrides remain reachable without a nested clipped viewport.
            for set in &project.texture_sets {
                    ui.push_id(set.id, |ui| {
                        let ids = draft.selection.texture_sets.as_mut().unwrap();
                        let mut enabled = ids.contains(&set.id);
                        let response = ui.checkbox(&mut enabled, format!("{} ({} × {})", set.name, set.resolution[0], set.resolution[1]));
                        self.workspace.regions.insert(format!("asset-export-set-{}", set.id), response.rect);
                        if response.changed() {
                            ids.retain(|id| *id != set.id);
                            if enabled { ids.push(set.id); }
                            else { draft.selection.set_overrides.retain(|o| o.texture_set_id != set.id); }
                        }
                        if !enabled { return; }
                        let mut customize = draft.selection.set_overrides.iter().any(|o| o.texture_set_id == set.id);
                        let response = ui.checkbox(&mut customize, "Override size, precision or maps");
                        self.workspace.regions.insert(format!("asset-export-override-{}", set.id), response.rect);
                        if response.changed() {
                            draft.selection.set_overrides.retain(|o| o.texture_set_id != set.id);
                            if customize { draft.selection.set_overrides.push(SetOverride {
                                texture_set_id: set.id, resolution: None, bit_depth: None, maps: None }); }
                        }
                        if let Some(over) = draft.selection.set_overrides.iter_mut().find(|o| o.texture_set_id == set.id) {
                            ui.indent("export-override", |ui| {
                                ui.horizontal(|ui| {
                                    let mut resize = over.resolution.is_some();
                                    let response = ui.checkbox(&mut resize, "Export size");
                                    self.workspace.regions.insert(format!("asset-export-resize-{}", set.id), response.rect);
                                    if response.changed() { over.resolution = resize.then_some(set.resolution); }
                                    if let Some(size) = &mut over.resolution {
                                        for (axis, value) in size.iter_mut().enumerate() {
                                            let response = ui.add(egui::DragValue::new(value).range(1..=8192).speed(1.));
                                            self.workspace.regions.insert(format!("asset-export-size-{}-{axis}", set.id), response.rect);
                                        }
                                        ui.label("px");
                                    }
                                });
                                let mut own_bits = over.bit_depth.is_some();
                                let response = ui.checkbox(&mut own_bits, "Set precision");
                                self.workspace.regions.insert(format!("asset-export-precision-{}", set.id), response.rect);
                                if response.changed() { over.bit_depth = own_bits.then_some(draft.bit_depth); }
                                if let Some(bits) = &mut over.bit_depth {
                                    precision(ui, bits, &format!("asset-export-set-bits-{}", set.id), &mut self.workspace.regions);
                                }
                                let mut own_maps = over.maps.is_some();
                                let response = ui.checkbox(&mut own_maps, "Set output maps");
                                self.workspace.regions.insert(format!("asset-export-own-maps-{}", set.id), response.rect);
                                if response.changed() { over.maps = own_maps.then(|| draft.selection.maps.clone().unwrap()); }
                                if let Some(maps) = &mut over.maps {
                                    map_controls(ui, maps, &definitions, &format!("asset-export-set-map-{}", set.id), &mut self.workspace.regions);
                                }
                            });
                        }
                    });
            }
            ui.separator();
            ui.label("New export folder");
            ui.horizontal(|ui| {
                let response = ui.add(egui::TextEdit::singleline(&mut draft.destination).desired_width(460.).hint_text("Paste a new folder path or browse…"));
                self.workspace.regions.insert("asset-export-destination".into(), response.rect);
                if ui.button("Browse…").clicked()
                    && let Some(path) = rfd::FileDialog::new().set_file_name("TexturedAsset").save_file() {
                    draft.destination = path.to_string_lossy().into();
                }
            });
            let plan = ExportOptions { resolution: None, preset: &draft.preset, bit_depth: draft.bit_depth,
                selection: &draft.selection }.plan(&project);
            let ready = match plan {
                Ok(plan) => { ui.label(format!("{} texture {} · {} maps",plan.len(),if plan.len()==1{"set"}else{"sets"},plan.iter().map(|p|p.maps.len()).sum::<usize>()));
                    ui.collapsing("Output files",|ui|{for set in &plan{for output in &set.outputs{ui.small(format!("{} / {} · {}-bit",set.set.name,output.filename,output.bit_depth));}}}); true },
                Err(error) => { ui.colored_label(Color32::YELLOW, error); false },
            };
            ui.small("Height stays 16-bit. Alpha/height maps retain PNG when the shared codec cannot preserve them. PSD contains map layers. Partial deliveries keep the complete mesh.");
            let button = ui.add_enabled(ready && !draft.destination.trim().is_empty(), egui::Button::new("Export"));
            self.workspace.regions.insert("asset-export-publish".into(), button.rect);
            export = button.clicked();
        });
        if let Some(action) = template_action {
            use template_ui::Action;
            let (path, save) = match action {
                Action::Load(path) => (path, false),
                Action::Save(path) => (path, true),
            };
            let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let params = if save {
                json!({"path":path,"template":draft.selection.template.clone().unwrap_or_default()})
            } else {
                json!({"path":path})
            };
            match self.asset_command_at(
                if save {
                    "asset.export.template.save"
                } else {
                    "asset.export.template.get"
                },
                params,
                &root,
            ) {
                Ok(value) => {
                    if save {
                        draft.template_notice = "Output template saved.".into();
                    } else {
                        match serde_json::from_value(value["template"].clone()) {
                            Ok(template) => {
                                template_ui::apply(&mut draft, Some(template));
                                draft.template_notice = "Output template loaded.".into();
                            }
                            Err(error) => draft.template_notice = error.to_string(),
                        }
                    }
                }
                Err(error) => draft.template_notice = error,
            }
        }
        if export {
            let path = std::path::PathBuf::from(draft.destination.trim());
            let root = if path.is_absolute() {
                path.parent().unwrap_or(Path::new(".")).to_path_buf()
            } else {
                self.bridge
                    .as_ref()
                    .map(|b| b.session.workspace.clone())
                    .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
            };
            let mut params = draft.request();
            params["path"] = json!(path);
            match self.asset_command_at("asset.export", params, &root) {
                Ok(value) => {
                    self.last_job = value["job_id"].as_u64();
                    open = false;
                }
                Err(error) => self.workspace.notice = error,
            }
        }
        if open {
            self.asset_ui.export_dialog = Some(draft);
        }
    }
}
