//! Selected-instance material placement drafts and view-only handles.
use super::*;
use crate::asset::object_projection::{Axis, Mapping};

#[derive(Default)]
pub(super) struct Draft {
    binding: Option<(u64, u64, u64, String)>,
    operation: Option<MaterialOperation>,
    handles: bool,
    error: Option<String>,
}

impl Workbench {
    pub(super) fn material_projection_handles_active(
        &self,
        project: &crate::asset::AssetProject,
        set: u64,
    ) -> bool {
        let draft = &self.asset_ui.material_projection;
        self.selected.is_some_and(|layer|draft.handles
            && draft.binding.as_ref()==Some(&(self.session.revision,set,layer,project.mesh.sha256.clone()))
            && matches!(&draft.operation,Some(MaterialOperation::Projection{mapping,..}) if !mapping.is_uv()))
    }
    pub(super) fn material_projection_properties(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        layer: &crate::asset::MaterialLayer,
    ) -> Option<MaterialOperation> {
        let binding = (
            self.session.revision,
            set,
            layer.id,
            project.mesh.sha256.clone(),
        );
        let mut draft = std::mem::take(&mut self.asset_ui.material_projection);
        if draft.binding.as_ref() != Some(&binding) {
            draft = Draft {
                binding: Some(binding),
                operation: Some(layer.operation.clone()),
                handles: true,
                error: None,
            };
        }
        if matches!(&layer.operation, MaterialOperation::Projection { mapping, .. } if mapping.is_uv()) {
            let [width, height] = project.texture_set(set).expect("selected set").resolution;
            let placement_applied = draft.operation.as_ref() == Some(&layer.operation);
            let button = ui.add_enabled(placement_applied, egui::Button::new("Convert to Paint"));
            self.workspace
                .regions
                .insert("asset-convert-to-paint".into(), button.rect);
            if placement_applied {
                ui.small(format!("Fixes placement at {width} × {height} so you can paint or erase the texture."));
            } else {
                ui.small("Apply material placement before converting to Paint.");
            }
            if button.clicked() {
                let root = self.bridge.as_ref().map(|bridge| bridge.session.workspace.clone())
                    .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                if let Err(error) = self.defer_native_asset_completion(
                    "asset.layer.convert_to_paint",
                    json!({"texture_set_id":set,"layer_id":layer.id}),
                    root,
                    stabilized::CommandCompletion::ConvertToPaint,
                ) {
                    self.workspace.notice = error;
                }
                return None;
            }
        }
        let previous = draft.operation.clone();
        let mut apply = false;
        let mut import = None;
        if let Some(MaterialOperation::Projection {
            mapping,
            images,
            offset,
            scale,
            rotation,
            repeat,
        }) = &mut draft.operation
        {
            let current = match mapping {
                Mapping::Uv => 0,
                Mapping::ObjectPlanar { .. } => 1,
                Mapping::Triplanar { .. } => 2,
            };
            let mut mode = current;
            let mapping_choice = egui::ComboBox::from_id_salt("material-projection-mapping")
                .selected_text(["UV placement", "Object planar", "Triplanar"][mode])
                .show_ui(ui, |ui| {
                    for (value, label) in ["UV placement", "Object planar", "Triplanar"]
                        .into_iter()
                        .enumerate()
                    {
                        let response = ui.selectable_value(&mut mode, value, label);
                        self.workspace
                            .regions
                            .insert(format!("asset-material-mapping-{value}"), response.rect);
                    }
                });
            self.workspace.regions.insert(
                "asset-material-mapping".into(),
                mapping_choice.response.rect,
            );
            if mode != current {
                let placement = match mapping {
                    Mapping::ObjectPlanar {
                        transform, height, ..
                    }
                    | Mapping::Triplanar {
                        transform, height, ..
                    } => Some((transform.clone(), *height)),
                    Mapping::Uv => None,
                };
                *mapping = match mode {
                    0 => Mapping::Uv,
                    _ => {
                        let mut next = Mapping::for_mesh(&project.mesh, mode == 2);
                        if let Some((old_transform, old_height)) = placement {
                            match &mut next {
                                Mapping::ObjectPlanar {
                                    transform, height, ..
                                }
                                | Mapping::Triplanar {
                                    transform, height, ..
                                } => {
                                    *transform = old_transform;
                                    *height = old_height;
                                }
                                _ => {}
                            }
                        }
                        next
                    }
                };
            }
            if let Mapping::ObjectPlanar { axis, .. } = mapping {
                ui.horizontal(|ui| {
                    ui.label("Project along");
                    for (value, label) in [(Axis::X, "X"), (Axis::Y, "Y"), (Axis::Z, "Z")] {
                        let response = ui.selectable_value(axis, value, label);
                        self.workspace.regions.insert(
                            format!("asset-material-axis-{}", label.to_ascii_lowercase()),
                            response.rect,
                        );
                    }
                });
            }
            if let Mapping::Triplanar {
                blend_sharpness, ..
            } = mapping
            {
                let response =
                    ui.add(egui::Slider::new(blend_sharpness, 1. ..=64.).text("Blend sharpness"));
                self.workspace
                    .regions
                    .insert("asset-material-sharpness".into(), response.rect);
            }
            if let Mapping::ObjectPlanar {
                transform, height, ..
            }
            | Mapping::Triplanar {
                transform, height, ..
            } = mapping
            {
                ui.small("Object-space placement · metres");
                vector_controls(
                    ui,
                    &mut self.workspace.regions,
                    "Position",
                    "position",
                    &mut transform.origin,
                    0.005,
                );
                vector_controls(
                    ui,
                    &mut self.workspace.regions,
                    "Tile size",
                    "tile",
                    &mut transform.tile_size,
                    0.005,
                );
                vector_controls(
                    ui,
                    &mut self.workspace.regions,
                    "Rotation °",
                    "rotation",
                    &mut transform.rotation_degrees,
                    0.5,
                );
                let reset = ui.button("Fit placement to model");
                self.workspace
                    .regions
                    .insert("asset-material-fit".into(), reset.rect);
                if reset.clicked() {
                    *transform =
                        crate::asset::object_projection::Transform::for_mesh(&project.mesh);
                }
                let response = ui.checkbox(&mut draft.handles, "Show placement handles");
                self.workspace
                    .regions
                    .insert("asset-material-handles".into(), response.rect);
                ui.small("Drag the centre to move; drag an axis square to resize. Right-drag to orbit. Apply updates the material.");
                if images.contains_key(&Channel::Height) {
                    ui.horizontal(|ui| {
                        ui.label("Height depth (m)");
                        let response =
                            ui.add(egui::DragValue::new(&mut height.scale_metres).speed(0.0001));
                        self.workspace
                            .regions
                            .insert("asset-material-height-depth".into(), response.rect);
                        ui.label("Midlevel");
                        let response =
                            ui.add(egui::DragValue::new(&mut height.midlevel).speed(0.01));
                        self.workspace
                            .regions
                            .insert("asset-material-height-midlevel".into(), response.rect);
                    });
                }
                ui.small("Different surfaces sharing the same UV texels cannot store different projected results.");
            }
            for channel in Channel::ALL {
                let mut resource = images.get(&channel).cloned();
                let label = format!(
                    "{} · {}",
                    channel_label(channel),
                    resource
                        .as_ref()
                        .and_then(|key| project.resources.get(key))
                        .map_or("None", |r| r.name.as_str())
                );
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt(("material-projection-image", channel.key()))
                        .width(185.)
                        .truncate()
                        .selected_text(label.as_str())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut resource, None, "None");
                            for (hash, image) in project.resources.iter().filter(|(_, r)| {
                                !r.bytes.starts_with(crate::asset::sampling::MAGIC)
                                    && !crate::asset::mesh_maps::is_blob(&r.bytes)
                            }) {
                                ui.selectable_value(&mut resource, Some(hash.clone()), &image.name);
                            }
                        })
                        .response
                        .on_hover_text(label);
                    let response = ui.small_button("Import");
                    self.workspace.regions.insert(
                        format!("asset-material-import-{}", channel.key()),
                        response.rect,
                    );
                    if response.clicked() {
                        import = Some(channel);
                    }
                });
                if let Some(hash) = resource {
                    images.insert(channel, hash);
                } else {
                    images.remove(&channel);
                }
            }
            let repeat_response = ui.checkbox(repeat, "Repeat material");
            self.workspace
                .regions
                .insert("asset-material-repeat".into(), repeat_response.rect);
            egui::CollapsingHeader::new("Texture offset and scale").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Offset");
                    for value in offset {
                        ui.add(egui::DragValue::new(value).speed(0.005));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Scale");
                    for value in scale {
                        ui.add(egui::DragValue::new(value).speed(0.005));
                    }
                });
                ui.add(
                    egui::DragValue::new(rotation)
                        .speed(0.01)
                        .prefix("Rotation (radians) "),
                );
            });
            if let Some(error) = &draft.error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
            ui.horizontal(|ui| {
                let changed = draft.operation.as_ref() != Some(&layer.operation);
                let response =
                    ui.add_enabled(changed, egui::Button::new("Apply material placement"));
                self.workspace
                    .regions
                    .insert("asset-material-apply".into(), response.rect);
                apply = response.clicked();
                let reset = ui.button("Reset draft");
                self.workspace
                    .regions
                    .insert("asset-material-reset".into(), reset.rect);
                if reset.clicked() {
                    draft.operation = Some(layer.operation.clone());
                    draft.error = None;
                }
            });
        }
        let mut operation = None;
        if apply {
            if let Some(MaterialOperation::Projection {
                mapping,
                scale,
                offset,
                rotation,
                images,
                ..
            }) = &draft.operation
            {
                let validation = mapping.validate().and_then(|_| {
                    if images.is_empty()
                        || scale.iter().any(|v| !v.is_finite() || v.abs() < 0.000001)
                        || offset.iter().any(|v| !v.is_finite())
                        || !rotation.is_finite()
                    {
                        Err(
                            "Choose an image and finite nonzero texture scale before applying."
                                .into(),
                        )
                    } else {
                        Ok(())
                    }
                });
                match validation {
                    Ok(()) => {
                        operation = draft.operation.clone();
                        draft.error = None;
                    }
                    Err(error) => draft.error = Some(error),
                }
            }
        }
        if previous != draft.operation && ui.input(|input| input.pointer.primary_down())
            && let Some(value) = draft.operation.clone() {
            self.asset_ui.set_live_property(live_paint::LiveProperty {
                revision: self.session.revision, set, layer: layer.id,
                value: live_paint::PropertyValue::Projection(value),
            });
        }
        self.asset_ui.material_projection = draft;
        if let Some(channel) = import {
            self.import_material_projection_image(set, layer.id, channel);
        }
        operation
    }

    fn import_material_projection_image(&mut self, set: u64, layer: u64, channel: Channel) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Image", &["png", "jpg", "jpeg", "webp", "tif", "tiff"])
            .pick_file()
        else {
            return;
        };
        let draft = &self.asset_ui.material_projection;
        let Some(operation) = draft.operation.clone() else {
            return;
        };
        let revision = self.session.revision;
        let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let params = json!({"path":path});
        let result = if self
            .session
            .requires_stabilized_preparation("asset.image.import", &params)
        {
            self.defer_native_asset_completion(
                "asset.image.import",
                params,
                root,
                stabilized::CommandCompletion::MaterialImage {
                    set,
                    layer,
                    revision,
                    channel,
                    draft: Box::new(operation),
                },
            )
        } else {
            self.asset_command_at("asset.image.import", params, &root)
                .and_then(|value| {
                    self.bind_material_projection_image(
                        set, layer, revision, channel, &operation, &value,
                    )
                })
        };
        if let Err(error) = result {
            self.workspace.notice = error;
        }
    }

    pub(super) fn bind_material_projection_image(
        &mut self,
        set: u64,
        layer: u64,
        revision: u64,
        channel: Channel,
        expected: &MaterialOperation,
        value: &Value,
    ) -> Result<(), String> {
        let hash = value["resource"]
            .as_str()
            .ok_or("Imported image identity missing")?;
        let asset = self
            .session
            .document
            .asset
            .as_ref()
            .ok_or("Image imported; the asset document changed.")?;
        let draft = &mut self.asset_ui.material_projection;
        let current_revision = self.session.revision;
        if value["revision"].as_u64() != Some(current_revision)
            || (current_revision != revision && revision.checked_add(1) != Some(current_revision))
            || self.asset_ui.set != Some(set)
            || self.selected != Some(layer)
            || draft.binding.as_ref() != Some(&(revision, set, layer, asset.mesh.sha256.clone()))
            || draft.operation.as_ref() != Some(expected)
            || !asset.resources.contains_key(hash)
        {
            return Err("Image imported. Placement or selection changed; choose the embedded image from the channel list.".into());
        }
        let Some(MaterialOperation::Projection { images, .. }) = &mut draft.operation else {
            return Err("Image imported; select its material layer to bind it.".into());
        };
        images.insert(channel, hash.to_owned());
        if let Some(binding) = &mut draft.binding {
            binding.0 = current_revision;
        }
        draft.error = None;
        self.workspace.notice =
            "Image imported. Apply material placement to use it on this layer.".into();
        Ok(())
    }

    pub(super) fn material_projection_handles(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        rect: egui::Rect,
        settings: &ViewSettings,
    ) {
        let Some(layer) = self.selected else {
            return;
        };
        let draft = &mut self.asset_ui.material_projection;
        if self.asset_ui.pending_command.is_some()
            || !draft.handles
            || draft.binding.as_ref()
                != Some(&(
                    self.session.revision,
                    set,
                    layer,
                    project.mesh.sha256.clone(),
                ))
        {
            return;
        }
        let previous = draft.operation.clone();
        let Some(MaterialOperation::Projection { mapping, .. }) = &mut draft.operation else {
            return;
        };
        let transform = match mapping {
            Mapping::ObjectPlanar { transform, .. } | Mapping::Triplanar { transform, .. } => {
                transform
            }
            _ => return,
        };
        let size = [
            rect.width().round().max(1.) as u32,
            rect.height().round().max(1.) as u32,
        ];
        let project_point = |point| {
            settings
                .camera
                .project_pixel(point, size)
                .ok()
                .map(|(p, _)| rect.min + egui::vec2(p[0], p[1]))
        };
        let Some(centre) = project_point(transform.origin) else {
            return;
        };
        let centre_rect = egui::Rect::from_center_size(centre, egui::vec2(16., 16.));
        let response = ui.interact(
            centre_rect,
            ui.id().with("material-position-handle"),
            Sense::drag(),
        );
        self.workspace
            .regions
            .insert("asset-material-position-handle".into(), centre_rect);
        ui.painter().circle_filled(centre, 6., egui::Color32::WHITE);
        if response.dragged() {
            let direction = (glam::Vec3::from(settings.camera.target)
                - glam::Vec3::from(settings.camera.eye))
            .normalize();
            let right = direction
                .cross(glam::Vec3::from(settings.camera.up))
                .normalize();
            let up = right.cross(direction);
            let distance = (glam::Vec3::from(transform.origin)
                - glam::Vec3::from(settings.camera.eye))
            .dot(direction)
            .max(settings.camera.near);
            let metres =
                2. * distance * (settings.camera.vertical_fov_degrees.to_radians() * 0.5).tan()
                    / rect.height().max(1.);
            let delta = placement_drag_delta(&response);
            transform.origin = (glam::Vec3::from(transform.origin)
                + (right * delta.x - up * delta.y) * metres)
                .to_array();
        }
        let rotation = transform.rotation();
        for axis in 0..3 {
            let direction = rotation.col(axis).as_vec3();
            let end = glam::Vec3::from(transform.origin) + direction * transform.tile_size[axis];
            let Some(point) = project_point(end.to_array()) else {
                continue;
            };
            let colour = [
                egui::Color32::LIGHT_RED,
                egui::Color32::LIGHT_GREEN,
                egui::Color32::LIGHT_BLUE,
            ][axis];
            ui.painter()
                .line_segment([centre, point], egui::Stroke::new(2_f32, colour));
            let handle = egui::Rect::from_center_size(point, egui::vec2(14., 14.));
            ui.painter().rect_filled(handle, 1., colour);
            let response = ui.interact(
                handle,
                ui.id().with(("material-tile-handle", axis)),
                Sense::drag(),
            );
            self.workspace
                .regions
                .insert(format!("asset-material-tile-handle-{axis}"), handle);
            if response.dragged() {
                let screen = point - centre;
                if screen.length_sq() > 4. {
                    let delta = placement_drag_delta(&response);
                    let factor = (1. + delta.dot(screen) / screen.length_sq()).clamp(0.1, 10.);
                    transform.tile_size[axis] = (transform.tile_size[axis] * factor).max(0.000001);
                }
            }
        }
        if previous != draft.operation && let Some(value) = draft.operation.clone() {
            self.asset_ui.set_live_property(live_paint::LiveProperty {
                revision: self.session.revision, set, layer,
                value: live_paint::PropertyValue::Projection(value),
            });
        }
    }
}

fn placement_drag_delta(response: &egui::Response) -> egui::Vec2 {
    // A press can share a frame with movement from another control. The press
    // origin bounds the first drag delta to movement that happened after it.
    if response.drag_started() {
        response.total_drag_delta().unwrap_or_default()
    } else {
        response.drag_delta()
    }
}

fn vector_controls(
    ui: &mut egui::Ui,
    regions: &mut std::collections::BTreeMap<String, egui::Rect>,
    label: &str,
    key: &str,
    values: &mut [f32; 3],
    speed: f64,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        for (axis, value) in values.iter_mut().enumerate() {
            let response = ui.add(
                egui::DragValue::new(value)
                    .speed(speed)
                    .prefix(["X ", "Y ", "Z "][axis]),
            );
            regions.insert(format!("asset-material-{key}-{axis}"), response.rect);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_placement_handles_ignore_motion_before_press() {
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "placement input",
        )
        .unwrap();
        let project = crate::asset::AssetProject::new(mesh, [16, 16]).unwrap();
        let view = ViewSettings::framed(&project.mesh);
        let operation = MaterialOperation::Projection {
            mapping: Mapping::for_mesh(&project.mesh, true),
            images: Default::default(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: true,
        };
        for name in [
            "asset-material-position-handle",
            "asset-material-tile-handle-0",
        ] {
            let mut app = Workbench::demo().unwrap();
            app.selected = Some(2);
            app.asset_ui.material_projection = Draft {
                binding: Some((app.session.revision, 1, 2, project.mesh.sha256.clone())),
                operation: Some(operation.clone()),
                handles: true,
                error: None,
            };
            let ctx = egui::Context::default();
            let mut frame = |events| {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 800.),
                    )),
                    events,
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let canvas = ui.available_rect_before_wrap();
                        app.material_projection_handles(ui, &project, 1, canvas, &view);
                    });
                });
                (
                    app.asset_ui.material_projection.operation.clone().unwrap(),
                    app.workspace.regions[name].center(),
                )
            };
            let (_, point) = frame(vec![egui::Event::PointerMoved(egui::pos2(30., 40.))]);
            let (on_press, _) = frame(vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            assert_eq!(on_press, operation, "A handle jumped on press: {name}");
            let (after_motion, _) =
                frame(vec![egui::Event::PointerMoved(point + egui::vec2(24., 8.))]);
            assert_ne!(
                after_motion, operation,
                "Held motion did not move handle: {name}"
            );
        }
    }

    #[test]
    fn material_projection_drawing_preserves_authored_values_and_import_binding_keeps_draft() {
        use sha2::{Digest, Sha256};
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "native placement draft",
        )
        .unwrap();
        let mut project = crate::asset::AssetProject::new(mesh, [16, 16]).unwrap();
        let bytes = crate::pixels::Pixels::new(8, 8, 4, [0.2, 0.4, 0.6, 1.].repeat(64))
            .unwrap()
            .png()
            .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(crate::asset::Resource {
                name: "Imported material map with a deliberately long filename.png".into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        let mapping = Mapping::for_mesh(&project.mesh, true);
        project.texture_sets[0]
            .layers
            .push(crate::asset::MaterialLayer::new(
                2,
                "Material",
                MaterialOperation::Projection {
                    mapping,
                    images: [(Channel::BaseColor, key.clone())].into(),
                    offset: [0.25, -0.5],
                    scale: [0.00001, 1000.],
                    rotation: 7.,
                    repeat: true,
                },
            ));
        let mut app = Workbench::demo().unwrap();
        let mut document = app.session.document.clone();
        document.set_asset(project).unwrap();
        app.session = crate::session::EditorSession::new(document);
        app.asset_ui.set = Some(1);
        app.selected = Some(2);
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let asset = document.asset.as_ref().unwrap();
        let layer = asset.layer(1, 2).unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|style| {
            style.spacing.item_spacing = egui::vec2(7., 6.);
            style.spacing.button_padding = egui::vec2(9., 5.);
        });
        // Exercise repeated resized inspector frames. A small per-frame width
        // demand can otherwise escape a single-frame layout assertion.
        for _ in 0..160 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 1000.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| app.ui(ctx));
        }
        let properties = app.workspace.regions["asset-properties-viewport"];
        assert!(
            properties.width() < 600.,
            "Projection controls must leave space for the asset viewport: {properties:?}"
        );
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        assert_eq!(
            app.asset_ui.material_projection.operation.as_ref(),
            Some(&layer.operation)
        );
        let draft = &mut app.asset_ui.material_projection;
        let Some(MaterialOperation::Projection {
            mapping: Mapping::Triplanar { transform, .. },
            ..
        }) = &mut draft.operation
        else {
            panic!("selected projection draft missing")
        };
        transform.tile_size = [0.3, 0.4, 0.5];
        let expected = draft.operation.clone().unwrap();
        app.bind_material_projection_image(
            1,
            2,
            revision,
            Channel::Roughness,
            &expected,
            &json!({"resource":key,"revision":revision}),
        )
        .unwrap();
        let Some(MaterialOperation::Projection {
            images,
            mapping: Mapping::Triplanar { transform, .. },
            ..
        }) = &app.asset_ui.material_projection.operation
        else {
            panic!("draft lost")
        };
        assert_eq!(transform.tile_size, [0.3, 0.4, 0.5]);
        assert_eq!(images[&Channel::Roughness], key);
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        let draft = app.asset_ui.material_projection.operation.clone();
        assert!(
            app.bind_material_projection_image(
                1,
                2,
                revision,
                Channel::Normal,
                &expected,
                &json!({"resource":key,"revision":revision})
            )
            .is_err()
        );
        assert_eq!(app.asset_ui.material_projection.operation, draft);
        assert!(
            app.bind_material_projection_image(
                1,
                2,
                revision,
                Channel::Normal,
                draft.as_ref().unwrap(),
                &json!({"resource":key,"revision":revision+1})
            )
            .is_err()
        );
        assert_eq!(app.session.document, document);
        app.selected = None;
        assert!(
            app.bind_material_projection_image(
                1,
                2,
                revision,
                Channel::Normal,
                draft.as_ref().unwrap(),
                &json!({"resource":key,"revision":revision})
            )
            .is_err()
        );
    }
}
