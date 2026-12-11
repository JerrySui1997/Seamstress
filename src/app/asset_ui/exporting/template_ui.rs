//! Artist-facing export templates: map names and visual component sources.
use super::*;
use crate::asset::export::template::{
    Component, OutputDefinition, OutputFormat, OutputSemantic, OutputTemplate,
};

pub(super) enum Action {
    Load(std::path::PathBuf),
    Save(std::path::PathBuf),
}

pub(super) fn apply(draft: &mut ExportDialog, template: Option<OutputTemplate>) {
    let keys = template
        .clone()
        .unwrap_or_default()
        .outputs
        .into_iter()
        .map(|o| o.id)
        .collect();
    draft.selection.template = template;
    draft.selection.maps = Some(keys);
    for item in &mut draft.selection.set_overrides {
        item.maps = None;
    }
    draft.template_index = 0;
}

fn new_key(template: &OutputTemplate) -> String {
    (1..=100)
        .map(|i| format!("output_{i}"))
        .find(|key| !template.outputs.iter().any(|o| o.id == *key))
        .unwrap_or_else(|| "output_new".into())
}

fn source_label(source: &Component) -> String {
    match source {
        Component::Constant { .. } => "Constant".into(),
        Component::Height { .. } => "Height (normalized)".into(),
        Component::Channel {
            channel, component, ..
        } => {
            let label = channel_label(*channel);
            if matches!(
                channel,
                Channel::BaseColor | Channel::Emission | Channel::Normal
            ) {
                format!("{label} {}", ["R", "G", "B", "A"][*component as usize])
            } else if *component == 0 {
                label.into()
            } else {
                format!("{label} component {component}")
            }
        }
    }
}

fn source_control(
    ui: &mut egui::Ui,
    source: &mut Component,
    index: usize,
    regions: &mut BTreeMap<String, egui::Rect>,
) {
    ui.horizontal(|ui| {
        ui.label(["R / Gray", "G / Alpha", "B", "A"][index]);
        let combo = egui::ComboBox::from_id_salt(("component", index))
            .selected_text(source_label(source))
            .width(180.)
            .show_ui(ui, |ui| {
                for channel in Channel::ALL {
                    if channel == Channel::Height {
                        ui.selectable_value(
                            source,
                            Component::Height { invert: false },
                            "Height (normalized)",
                        );
                        continue;
                    }
                    let count = if matches!(
                        channel,
                        Channel::BaseColor | Channel::Emission | Channel::Normal
                    ) {
                        3
                    } else {
                        1
                    };
                    for component in 0..count {
                        let value = Component::Channel {
                            channel,
                            component,
                            invert: false,
                        };
                        ui.selectable_value(source, value.clone(), source_label(&value));
                    }
                }
                ui.selectable_value(source, Component::Constant { value: 1. }, "Constant");
            });
        regions.insert(
            format!("asset-export-component-{index}"),
            combo.response.rect,
        );
        match source {
            Component::Constant { value } => {
                ui.add(egui::DragValue::new(value).range(0.0..=1.).speed(0.01));
            }
            Component::Channel { invert, .. } | Component::Height { invert } => {
                let r = ui.checkbox(invert, "Invert");
                regions.insert(format!("asset-export-component-invert-{index}"), r.rect);
            }
        }
    });
}

pub(super) fn controls(
    ui: &mut egui::Ui,
    draft: &mut ExportDialog,
    regions: &mut BTreeMap<String, egui::Rect>,
) -> Option<Action> {
    let mut action = None;
    ui.strong("Output template");
    ui.horizontal_wrapped(|ui| {
        let standard = ui.button("Standard maps");
        regions.insert("asset-export-template-standard".into(), standard.rect);
        if standard.clicked() {
            apply(draft, None);
        }
        let orm = ui.button("ORM packing");
        regions.insert("asset-export-template-orm".into(), orm.rect);
        if orm.clicked() {
            let mut template = OutputTemplate {
                name: "ORM material maps".into(),
                ..Default::default()
            };
            template.outputs.retain(|o| {
                matches!(
                    o.binding,
                    Some(OutputMap::BaseColor | OutputMap::Normal | OutputMap::Height)
                )
            });
            template.outputs.push(OutputDefinition {
                id: "orm".into(),
                label: "Occlusion / roughness / metallic".into(),
                semantic: OutputSemantic::Data,
                channels: vec![Channel::Occlusion, Channel::Roughness, Channel::Metallic]
                    .into_iter()
                    .map(|channel| Component::Channel {
                        channel,
                        component: 0,
                        invert: false,
                    })
                    .collect(),
                binding: None,
                format: None,
                bit_depth: None,
                filename: None,
            });
            apply(draft, Some(template));
        }
        let customize = ui.button("Customize…");
        regions.insert("asset-export-template-customize".into(), customize.rect);
        if customize.clicked() && draft.selection.template.is_none() {
            apply(draft, Some(OutputTemplate::default()));
        }
        let load = ui.button("Load template…");
        regions.insert("asset-export-template-load".into(), load.rect);
        if load.clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Output template", &["json"])
                .pick_file()
        {
            action = Some(Action::Load(path));
        }
        let save = ui.button("Save template…");
        regions.insert("asset-export-template-save".into(), save.rect);
        if save.clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_file_name("output-template.json")
                .save_file()
        {
            action = Some(Action::Save(path));
        }
    });
    let Some(template) = &mut draft.selection.template else {
        ui.small("Standard maps preserve the established material outputs. Customize to pack channels or change file names.");
        return action;
    };
    ui.horizontal(|ui| {
        ui.label("Template name");
        ui.text_edit_singleline(&mut template.name);
    });
    ui.horizontal(|ui| {ui.label("File names");let r=ui.text_edit_singleline(&mut template.filename);
        regions.insert("asset-export-filename-pattern".into(),r.rect);
        r.on_hover_text("File stem only. Tokens: {map}, {set}, {set_id}, {width}, {height}. Folders and reserved names are rejected.");});
    draft.template_index = draft
        .template_index
        .min(template.outputs.len().saturating_sub(1));
    ui.horizontal_wrapped(|ui| {
        let selected = template
            .outputs
            .get(draft.template_index)
            .map(|o| o.id.as_str())
            .unwrap_or("Choose map");
        let combo = egui::ComboBox::from_id_salt("export-map-editor")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (index, output) in template.outputs.iter().enumerate() {
                    let r = ui.selectable_value(&mut draft.template_index, index, &output.id);
                    regions.insert(format!("asset-export-edit-map-{index}"), r.rect);
                }
            });
        regions.insert("asset-export-edit-map".into(), combo.response.rect);
        let add = ui.add_enabled(template.outputs.len() < 32, egui::Button::new("Add map"));
        regions.insert("asset-export-add-map".into(), add.rect);
        if add.clicked() {
            let id = new_key(template);
            if let Some(maps) = &mut draft.selection.maps {
                maps.push(id.clone());
            }
            template.outputs.push(OutputDefinition {
                id,
                label: "Custom map".into(),
                semantic: OutputSemantic::Data,
                channels: vec![Component::Constant { value: 1. }],
                binding: None,
                format: None,
                bit_depth: None,
                filename: None,
            });
            draft.template_index = template.outputs.len() - 1;
        }
        if ui
            .add_enabled(
                template.outputs.len() < 32 && !template.outputs.is_empty(),
                egui::Button::new("Duplicate"),
            )
            .clicked()
        {
            let mut output = template.outputs[draft.template_index].clone();
            output.id = new_key(template);
            output.binding = None;
            output.filename = None;
            if let Some(maps) = &mut draft.selection.maps {
                maps.push(output.id.clone());
            }
            template.outputs.push(output);
            draft.template_index = template.outputs.len() - 1;
        }
        if ui
            .add_enabled(template.outputs.len() > 1, egui::Button::new("Remove"))
            .clicked()
        {
            let old = template.outputs.remove(draft.template_index).id;
            draft.template_index = draft.template_index.saturating_sub(1);
            if let Some(maps) = &mut draft.selection.maps {
                maps.retain(|key| key != &old);
            }
            for item in &mut draft.selection.set_overrides {
                if let Some(maps) = &mut item.maps {
                    maps.retain(|key| key != &old);
                }
            }
        }
    });
    let Some(output) = template.outputs.get_mut(draft.template_index) else {
        return action;
    };
    let old_key = output.id.clone();
    ui.horizontal(|ui| {
        ui.label("Map file name");
        let r = ui.text_edit_singleline(&mut output.id);
        regions.insert("asset-export-map-key".into(), r.rect);
    });
    if old_key != output.id {
        if let Some(maps) = &mut draft.selection.maps {
            for key in maps {
                if *key == old_key {
                    *key = output.id.clone();
                }
            }
        }
        for item in &mut draft.selection.set_overrides {
            if let Some(maps) = &mut item.maps {
                for key in maps {
                    if *key == old_key {
                        *key = output.id.clone();
                    }
                }
            }
        }
    }
    ui.horizontal(|ui| {
        ui.label("Display name");
        ui.text_edit_singleline(&mut output.label);
    });
    let before = output.semantic;
    ui.horizontal(|ui| {
        ui.label("Map type");
        egui::ComboBox::from_id_salt("output-semantic")
            .selected_text(format!("{:?}", output.semantic))
            .show_ui(ui, |ui| {
                for (kind, label) in [
                    (OutputSemantic::Colour, "Colour"),
                    (OutputSemantic::Data, "Data"),
                    (OutputSemantic::Normal, "Normal"),
                    (OutputSemantic::Height, "Height"),
                ] {
                    ui.selectable_value(&mut output.semantic, kind, label);
                }
            });
    });
    if before != output.semantic {
        output.binding = None;
        output.channels = match output.semantic {
            OutputSemantic::Colour => (0..3)
                .map(|component| Component::Channel {
                    channel: Channel::BaseColor,
                    component,
                    invert: false,
                })
                .collect(),
            OutputSemantic::Normal => (0..3)
                .map(|component| Component::Channel {
                    channel: Channel::Normal,
                    component,
                    invert: false,
                })
                .collect(),
            OutputSemantic::Height => vec![Component::Height { invert: false }],
            OutputSemantic::Data => vec![Component::Constant { value: 1. }],
        };
    }
    if !matches!(
        output.semantic,
        OutputSemantic::Normal | OutputSemantic::Height
    ) {
        let mut count = output.channels.len();
        ui.horizontal(|ui| {
            ui.label("Components");
            egui::ComboBox::from_id_salt("component-count")
                .selected_text(["Gray", "Gray + alpha", "RGB", "RGBA"][count - 1])
                .show_ui(ui, |ui| {
                    for (n, label) in [(1, "Gray"), (2, "Gray + alpha"), (3, "RGB"), (4, "RGBA")] {
                        ui.selectable_value(&mut count, n, label);
                    }
                });
        });
        if count != output.channels.len() {
            output
                .channels
                .resize(count, Component::Constant { value: 1. });
            output.binding = None;
        }
    }
    for (index, source) in output.channels.iter_mut().enumerate() {
        source_control(ui, source, index, regions);
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Format");
        egui::ComboBox::from_id_salt("map-format")
            .selected_text(output.format.map_or("Shared", format_label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut output.format, None, "Shared");
                for format in [
                    OutputFormat::Png,
                    OutputFormat::Tga,
                    OutputFormat::Tiff,
                    OutputFormat::Jpeg,
                ] {
                    ui.selectable_value(&mut output.format, Some(format), format_label(format));
                }
            });
        ui.label("Precision");
        egui::ComboBox::from_id_salt("map-depth")
            .selected_text(
                output
                    .bit_depth
                    .map_or("Shared", |v| if v == 16 { "16-bit" } else { "8-bit" }),
            )
            .show_ui(ui, |ui| {
                for (bits, label) in [(None, "Shared"), (Some(8), "8-bit"), (Some(16), "16-bit")] {
                    ui.selectable_value(&mut output.bit_depth, bits, label);
                }
            });
    });
    ui.collapsing("Advanced map options", |ui| {
        let mut custom_name = output.filename.is_some();
        if ui
            .checkbox(&mut custom_name, "Custom file name pattern")
            .changed()
        {
            output.filename = custom_name.then(|| "{map}".into());
        }
        if let Some(name) = &mut output.filename {
            ui.text_edit_singleline(name);
        }
        egui::ComboBox::from_id_salt("output-binding")
            .selected_text(output.binding.map_or("No engine binding", OutputMap::label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut output.binding, None, "No engine binding");
                for role in OutputMap::ALL {
                    ui.selectable_value(&mut output.binding, Some(role), role.label());
                }
            });
    });
    action
}

pub(super) fn format_label(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::Png => "PNG",
        OutputFormat::Tga => "TGA (8-bit)",
        OutputFormat::Tiff => "TIFF",
        OutputFormat::Jpeg => "JPEG (lossy)",
        OutputFormat::Psd => "PSD map layers",
    }
}
