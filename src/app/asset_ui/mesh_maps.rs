//! Selected data-provider drafts. Geometry/preview processing stays in Rust jobs.
use super::*;
use crate::asset::mesh_maps::{
    ImportEncoding, ImportSpec, MeshMapKind, MeshMapSettings, MeshMapSource,
};

pub(super) struct MeshMapDraft {
    binding: Option<(u64, u64, u64)>,
    stored: MeshMapSettings,
    settings: MeshMapSettings,
    role: MeshMapKind,
    encoding: ImportEncoding,
    curvature_scale: f32,
    path: String,
    root: Option<std::path::PathBuf>,
    preparing: Option<String>,
    inspection: Option<Value>,
    rgba: Option<([usize; 2], Vec<u8>)>,
    texture: Option<egui::TextureHandle>,
}
impl Default for MeshMapDraft {
    fn default() -> Self {
        Self {
            binding: None,
            stored: Default::default(),
            settings: Default::default(),
            role: MeshMapKind::Ao,
            encoding: ImportEncoding::Unorm,
            curvature_scale: 1.,
            path: String::new(),
            root: None,
            preparing: None,
            inspection: None,
            rgba: None,
            texture: None,
        }
    }
}
impl MeshMapDraft {
    fn reconcile(&mut self, binding: (u64, u64, u64), source: &MeshMapSource) {
        if self.binding != Some(binding) {
            *self = Self {
                binding: Some(binding),
                stored: source.settings.clone(),
                settings: source.settings.clone(),
                ..Default::default()
            };
        } else if self.stored != source.settings {
            self.stored = source.settings.clone();
            self.settings = source.settings.clone();
        }
        if self.inspection.as_ref().is_some_and(|value| {
            source
                .bindings
                .get(&self.role)
                .is_none_or(|binding| value["resource"].as_str() != Some(binding.resource.as_str()))
        }) {
            self.inspection = None;
            self.rgba = None;
            self.texture = None;
        }
    }
    pub(super) fn accept(&mut self, value: &Value) {
        use base64::Engine as _;
        self.preparing = None;
        if value.get("covered_texels").is_some() && value.get("kind").is_some() {
            let mut metadata = value.clone();
            metadata.as_object_mut().unwrap().remove("preview");
            self.inspection = Some(metadata);
            if let (Some(w), Some(h), Some(encoded)) = (
                value["preview"]["resolution"][0].as_u64(),
                value["preview"]["resolution"][1].as_u64(),
                value["preview"]["rgba_base64"].as_str(),
            ) {
                if w > 0 && h > 0 && w <= 128 && h <= 128 {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) {
                        if bytes.len() == w as usize * h as usize * 4 {
                            self.rgba = Some(([w as usize, h as usize], bytes));
                            self.texture = None;
                        }
                    }
                }
            }
        } else {
            self.inspection = None;
            self.rgba = None;
            self.texture = None;
        }
    }
    pub(super) fn summary(&self) -> Value {
        json!({
            "resolution": self.settings.resolution,
            "roles": self.settings.roles,
            "role": self.role,
            "preparing": self.preparing.is_some(),
            "preview_ready": self.rgba.is_some(),
            "inspection": self.inspection,
            "path": self.path,
        })
    }
}

enum Action {
    Generate(MeshMapSettings),
    Import {
        kind: MeshMapKind,
        path: String,
        root: Option<std::path::PathBuf>,
        spec: ImportSpec,
    },
    Inspect(MeshMapKind),
}
fn controls(
    ui: &mut egui::Ui,
    draft: &mut MeshMapDraft,
    project: &crate::asset::AssetProject,
    set: u64,
    source: &MeshMapSource,
    regions: &mut BTreeMap<String, egui::Rect>,
    busy: bool,
) -> Option<Action> {
    let mut action = None;
    ui.label("Geometry maps guide dirt, edge wear and directional masks. They do not paint a material by themselves.");
    ui.add_enabled_ui(!busy, |ui| {
        let response = egui::ComboBox::from_id_salt("mesh-map-resolution")
            .selected_text(format!(
                "{} × {}",
                draft.settings.resolution[0], draft.settings.resolution[1]
            ))
            .show_ui(ui, |ui| {
                for size in [64, 128, 256, 512, 1024, 2048] {
                    let r = ui.selectable_value(
                        &mut draft.settings.resolution,
                        [size, size],
                        format!("{size} × {size}"),
                    );
                    regions.insert(format!("asset-mesh-map-resolution-{size}"), r.rect);
                }
            });
        regions.insert("asset-mesh-map-resolution".into(), response.response.rect);
        for kind in MeshMapKind::ALL {
            let mut selected = draft.settings.roles.contains(&kind);
            let r = ui.checkbox(&mut selected, kind.label());
            regions.insert(format!("asset-mesh-map-role-{}", kind.key()), r.rect);
            if r.changed() {
                if selected {
                    draft.settings.roles.push(kind);
                } else {
                    draft.settings.roles.retain(|k| *k != kind);
                }
            }
        }
        if draft.settings.roles.contains(&MeshMapKind::Ao) {
            let mut distance = draft.settings.ao_distance * 100.;
            let r = ui.add(
                egui::Slider::new(&mut distance, 0.1..=100.)
                    .logarithmic(true)
                    .text("Occlusion distance (%)"),
            );
            regions.insert("asset-mesh-map-ao-distance".into(), r.rect);
            if r.changed() {
                draft.settings.ao_distance = distance / 100.;
            }
            let r = egui::ComboBox::from_id_salt("mesh-map-ao-quality")
                .selected_text(format!("{} samples", draft.settings.ao_samples))
                .show_ui(ui, |ui| {
                    for quality in [8, 16, 32, 64, 128] {
                        let r = ui.selectable_value(
                            &mut draft.settings.ao_samples,
                            quality,
                            format!("{quality} samples"),
                        );
                        regions.insert(format!("asset-mesh-map-quality-{quality}"), r.rect);
                    }
                });
            regions.insert("asset-mesh-map-quality".into(), r.response.rect);
        }
        let r = egui::ComboBox::from_id_salt("mesh-map-region")
            .selected_text(
                draft
                    .settings
                    .selection
                    .and_then(|id| project.selections.iter().find(|s| s.id == id))
                    .map(|s| s.name.as_str())
                    .unwrap_or("Whole texture set"),
            )
            .show_ui(ui, |ui| {
                let r =
                    ui.selectable_value(&mut draft.settings.selection, None, "Whole texture set");
                regions.insert("asset-mesh-map-region-whole".into(), r.rect);
                for selection in &project.selections {
                    if selection.mesh_hash == project.mesh.sha256 {
                        let r = ui.selectable_value(
                            &mut draft.settings.selection,
                            Some(selection.id),
                            &selection.name,
                        );
                        regions.insert(format!("asset-mesh-map-region-{}", selection.id), r.rect);
                    }
                }
            });
        regions.insert("asset-mesh-map-region".into(), r.response.rect);
        let r = ui.button("Generate maps");
        regions.insert("asset-mesh-map-generate".into(), r.rect);
        if r.clicked() {
            action = Some(Action::Generate(draft.settings.clone()));
        }
    });
    ui.separator();
    ui.label("Inspect or import");
    let old_role = draft.role;
    let r = egui::ComboBox::from_id_salt("mesh-map-role")
        .selected_text(draft.role.label())
        .show_ui(ui, |ui| {
            for kind in MeshMapKind::ALL {
                let r = ui.selectable_value(&mut draft.role, kind, kind.label());
                regions.insert(
                    format!("asset-mesh-map-inspect-role-{}", kind.key()),
                    r.rect,
                );
            }
        });
    regions.insert("asset-mesh-map-inspect-role".into(), r.response.rect);
    if old_role != draft.role {
        draft.inspection = None;
        draft.rgba = None;
        draft.texture = None;
    }
    if let Some(binding) = source.bindings.get(&draft.role) {
        ui.label(format!(
            "Stored {} × {} · geometry data",
            binding.resolution[0], binding.resolution[1]
        ));
    } else {
        ui.label("This role has not been generated or imported yet.");
    }
    let r = ui.add_enabled(
        !busy && source.bindings.contains_key(&draft.role),
        egui::Button::new("Inspect map"),
    );
    regions.insert("asset-mesh-map-inspect".into(), r.rect);
    if r.clicked() {
        action = Some(Action::Inspect(draft.role));
    }
    if let Some(value) = &draft.inspection {
        ui.label(format!("{} covered texels", value["covered_texels"]));
        ui.label(format!(
            "Range {} to {}",
            value["minimum"], value["maximum"]
        ));
    }
    if draft.texture.is_none() {
        if let Some((size, rgba)) = &draft.rgba {
            draft.texture = Some(ui.ctx().load_texture(
                "selected-mesh-map",
                egui::ColorImage::from_rgba_unmultiplied(*size, rgba),
                egui::TextureOptions::NEAREST,
            ));
        }
    }
    if let Some(texture) = &draft.texture {
        let r = ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(192., 192.)));
        regions.insert("asset-mesh-map-preview".into(), r.rect);
    }
    ui.add_enabled_ui(!busy, |ui| {
        let r = ui.text_edit_singleline(&mut draft.path);
        regions.insert("asset-mesh-map-path".into(), r.rect);
        if r.changed() {
            draft.root = None;
        }
        if ui.button("Browse map…").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Geometry map", &["twmap", "png", "tif", "tiff", "tga"])
                .pick_file()
            {
                draft.root = path.parent().map(Path::to_owned);
                draft.path = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                if path.extension().is_some_and(|ext| ext == "twmap") {
                    draft.encoding = ImportEncoding::Canonical;
                    draft.curvature_scale = 1.;
                }
            }
        }
        let r = egui::ComboBox::from_id_salt("mesh-map-encoding")
            .selected_text(match draft.encoding {
                ImportEncoding::Canonical => "Canonical geometry data",
                ImportEncoding::Unorm => "Normalized PNG data",
                ImportEncoding::Signed => "Direct signed/object values",
            })
            .show_ui(ui, |ui| {
                for (value, label) in [
                    (ImportEncoding::Canonical, "Canonical geometry data"),
                    (ImportEncoding::Unorm, "Normalized PNG data"),
                    (ImportEncoding::Signed, "Direct signed/object values"),
                ] {
                    let r = ui.selectable_value(&mut draft.encoding, value, label);
                    regions.insert(format!("asset-mesh-map-encoding-{value:?}"), r.rect);
                }
            });
        regions.insert("asset-mesh-map-encoding".into(), r.response.rect);
        if draft.role == MeshMapKind::Curvature && draft.encoding != ImportEncoding::Canonical {
            let r = ui.add(
                egui::Slider::new(&mut draft.curvature_scale, 0.01..=100.)
                    .logarithmic(true)
                    .text("Curvature scale"),
            );
            regions.insert("asset-mesh-map-curvature-scale".into(), r.rect);
        }
        let r = ui.add_enabled(!draft.path.is_empty(), egui::Button::new("Import map"));
        regions.insert("asset-mesh-map-import".into(), r.rect);
        if r.clicked() {
            let (bounds_min, bounds_max) = project.mesh.bounds();
            action = Some(Action::Import {
                kind: draft.role,
                path: draft.path.clone(),
                root: draft.root.clone(),
                spec: ImportSpec {
                    mesh_hash: project.mesh.sha256.clone(),
                    bounds_min,
                    bounds_max,
                    encoding: draft.encoding,
                    curvature_scale: if draft.encoding == ImportEncoding::Canonical {
                        1.
                    } else {
                        draft.curvature_scale
                    },
                },
            });
        }
    });
    egui::CollapsingHeader::new("Advanced map details")
        .default_open(false)
        .show(ui, |ui| {
            ui.label("UV0 · object axes · Data values. Curvature is signed mean curvature × mesh diagonal; no normal-Y export flip applies. Position uses whole-object bounds.");
            if let Ok(estimate) = crate::asset::mesh_maps::estimate(project, &draft.settings) {
                let mib = 1024. * 1024.;
                ui.label(format!(
                    "New output: {:.1} MiB · transient allowance: {:.1} MiB · peak including current resources: {:.1} MiB",
                    estimate.output_bytes as f64 / mib,
                    estimate.scratch_bytes as f64 / mib,
                    estimate.peak_bytes as f64 / mib,
                ));
            }
            ui.label(format!("Texture set {set} · mesh {}", project.mesh.sha256));
        });
    action
}

impl Workbench {
    pub(super) fn mesh_map_controls(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        layer: &crate::asset::MaterialLayer,
    ) {
        let MaterialOperation::MeshMaps(source) = &layer.operation else {
            return;
        };
        self.asset_ui
            .mesh_maps
            .reconcile((self.session.brush_document_epoch(), set, layer.id), source);
        if self.asset_ui.pending_command.is_none() {
            self.asset_ui.mesh_maps.preparing = None;
        }
        let action = controls(
            ui,
            &mut self.asset_ui.mesh_maps,
            project,
            set,
            source,
            &mut self.workspace.regions,
            self.asset_ui.pending_command.is_some(),
        );
        if let Some(action) = action {
            let workspace = self
                .bridge
                .as_ref()
                .map(|b| b.session.workspace.clone())
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            let (method, params, root) = match action {
                Action::Generate(settings) => (
                    "asset.mesh_map.generate",
                    json!({"texture_set_id":set,"layer_id":layer.id,"settings":settings}),
                    workspace,
                ),
                Action::Inspect(kind) => (
                    "asset.mesh_map.inspect",
                    json!({"texture_set_id":set,"layer_id":layer.id,"kind":kind,"preview":true}),
                    workspace,
                ),
                Action::Import {
                    kind,
                    path,
                    root,
                    spec,
                } => (
                    "asset.mesh_map.import",
                    json!({"texture_set_id":set,"layer_id":layer.id,"kind":kind,"path":path,"source":spec}),
                    root.unwrap_or(workspace),
                ),
            };
            match self.defer_native_asset_completion(
                method,
                params,
                root,
                stabilized::CommandCompletion::MeshMaps,
            ) {
                Ok(()) => {
                    if self.asset_ui.pending_command.is_some() {
                        self.asset_ui.mesh_maps.preparing =
                            Some(format!("native-layer-{}", self.asset_ui.next_command_id));
                    }
                }
                Err(error) => self.workspace.notice = error,
            }
        }
    }
    pub(super) fn mesh_map_pending_controls(&mut self, ui: &mut egui::Ui, request: &str) -> bool {
        if self.asset_ui.mesh_maps.preparing.as_deref() != Some(request) {
            return false;
        }
        ui.label("Preparing geometry maps…");
        let button = ui.button("Cancel map action");
        self.workspace
            .regions
            .insert("asset-mesh-map-cancel".into(), button.rect);
        if button.clicked()
            && let Err(error) = self.session.command(
                "paint.preparation.cancel",
                json!({
                    "expected_revision": self.session.revision,
                    "session_id": self.session.session_id,
                    "target_request_id": request,
                }),
                &std::env::current_dir().unwrap_or_default(),
            )
        {
            self.workspace.notice = error;
        }
        true
    }
}
