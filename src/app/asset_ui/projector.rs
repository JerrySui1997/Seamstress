//! Selected-layer projector drafts and a bounded, view-only image overlay.
use super::*;
use crate::asset::projector::{PreviewWorker, StencilChannel, StencilSettings};

pub(super) struct Preview {
    worker: PreviewWorker,
    wanted: Option<String>,
    texture: Option<(String, egui::TextureHandle)>,
    pixels: Option<egui::ColorImage>,
    repeat: bool,
    error: Option<String>,
    visible: bool,
    opacity: f32,
}
impl Default for Preview {
    fn default() -> Self {
        Self {
            worker: Default::default(),
            wanted: None,
            texture: None,
            pixels: None,
            repeat: false,
            error: None,
            visible: true,
            opacity: 0.35,
        }
    }
}
impl Preview {
    pub(super) fn reset(&mut self) {
        self.worker.cancel();
        self.wanted = None;
        self.texture = None;
        self.pixels = None;
        self.error = None;
    }
}

fn image_choice(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    image: &mut Option<String>,
    project: &crate::asset::AssetProject,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(
            image
                .as_ref()
                .map(|key| {
                    project
                        .resources
                        .get(key)
                        .map_or("Unavailable image", |r| r.name.as_str())
                })
                .unwrap_or("None"),
        )
        .show_ui(ui, |ui| {
            ui.selectable_value(image, None, "None");
            for (key, resource) in project
                .resources
                .iter()
                .filter(|(_, resource)| !resource.bytes.starts_with(crate::asset::sampling::MAGIC))
                .take(512)
            {
                ui.selectable_value(image, Some(key.clone()), &resource.name);
            }
        })
        .response
        .on_hover_text(label);
}
impl Workbench {
    pub(super) fn brush_projector_controls(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        layer: u64,
    ) {
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        let mut settings = tool.projector.clone();
        let mut import = None;
        let header=egui::CollapsingHeader::new("Stencil and projection").id_salt("paint-projector")
            .default_open(settings.enabled).show(ui,|ui| {
                let enabled=ui.checkbox(&mut settings.enabled,"Enable projector");
                self.workspace.regions.insert("asset-projector-enabled".into(),enabled.rect);
                ui.small("Place an image over the 3D view, then brush it onto the selected layer. Each stroke keeps this camera and placement.");
                ui.label("Stencil · coverage mask");
                let mut image=settings.stencil.as_ref().map(|s|s.image.clone());
                image_choice(ui,"projector-stencil-image","Stencil image",&mut image,project);
                if image!=settings.stencil.as_ref().map(|s|s.image.clone()) {
                    settings.stencil=image.map(|image|StencilSettings {image,..Default::default()});
                }
                let response=ui.button("Import stencil…");
                self.workspace.regions.insert("asset-projector-import-stencil".into(),response.rect);
                if response.clicked(){import=Some(None);}
                if let Some(stencil)=&mut settings.stencil {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut stencil.channel,StencilChannel::Luminance,"Luminance");
                        ui.selectable_value(&mut stencil.channel,StencilChannel::Alpha,"Alpha");
                        ui.checkbox(&mut stencil.inverted,"Invert");
                    });
                    ui.add(egui::Slider::new(&mut stencil.opacity,0. ..=1.).text("Stencil opacity"));
                }
                ui.separator();
                let channel=self.asset_ui.channel;
                ui.label(format!("Projected {} image",channel_label(channel).to_lowercase()));
                let mut image=settings.images.get(&channel).cloned();
                image_choice(ui,"projector-material-image","Projected material image",&mut image,project);
                match image {Some(image)=>{settings.images.insert(channel,image);},None=>{settings.images.remove(&channel);}}
                let response=ui.button("Import projected image…");
                self.workspace.regions.insert("asset-projector-import-image".into(),response.rect);
                if response.clicked(){import=Some(Some(channel));}
                if !settings.images.is_empty() {ui.small(format!("Image channels: {}. Select a material channel to change its image.",settings.images.keys().map(|&c|channel_label(c)).collect::<Vec<_>>().join(", ")));}
                ui.separator();
                for axis in 0..2 {
                    ui.horizontal_wrapped(|ui| {
                        let mut shift=settings.offset[axis]*100.;
                        let response=ui.add(egui::DragValue::new(&mut shift).speed(0.5).prefix(if axis==0 {"Horizontal "}else{"Vertical "}).suffix("%"));
                        self.workspace.regions.insert(format!("asset-projector-offset-{axis}"),response.rect);
                        if response.changed(){settings.offset[axis]=(shift/100.).clamp(-4096.,4096.);}
                        let mut scale=settings.scale[axis].abs()*100.;
                        let response=ui.add(egui::DragValue::new(&mut scale).speed(0.5).range(100./4096. ..=409600.).prefix(if axis==0{"Width "}else{"Height "}).suffix("%"));
                        if response.changed(){settings.scale[axis]=scale/100.*settings.scale[axis].signum();}
                        let mut mirror=settings.scale[axis]<0.;
                        if ui.checkbox(&mut mirror,"Mirror").changed(){settings.scale[axis]=settings.scale[axis].abs()*if mirror{-1.}else{1.};}
                    });
                }
                let rotation=ui.add(egui::Slider::new(&mut settings.rotation_degrees,-360. ..=360.).text("Rotation °"));
                self.workspace.regions.insert("asset-projector-rotation".into(),rotation.rect);
                ui.checkbox(&mut settings.repeat,"Repeat image");
                ui.checkbox(&mut settings.front_faces_only,"Front-facing surfaces only");
                if settings.images.contains_key(&Channel::Height) {
                    let mut mm=settings.height_scale_metres*1000.;
                    if ui.add(egui::DragValue::new(&mut mm).range(-1000. ..=1000.).speed(0.1).prefix("Height scale ").suffix(" mm")).changed(){settings.height_scale_metres=mm/1000.;}
                    ui.add(egui::Slider::new(&mut settings.height_midpoint,0. ..=1.).text("Height midpoint"));
                }
                ui.horizontal(|ui| {
                    let reset=ui.button("Reset placement");
                    self.workspace.regions.insert("asset-projector-reset".into(),reset.rect);
                    if reset.clicked(){settings.offset=[0.;2];settings.scale=[1.;2];settings.rotation_degrees=0.;}
                    let clear=ui.button("Clear projector");
                    self.workspace.regions.insert("asset-projector-clear".into(),clear.rect);
                    if clear.clicked(){settings=Default::default();}
                });
                ui.checkbox(&mut self.asset_ui.projector_preview.visible,"Show image overlay");
                ui.add(egui::Slider::new(&mut self.asset_ui.projector_preview.opacity,0. ..=1.).text("Overlay opacity"));
                if let Some(error)=&self.asset_ui.projector_preview.error {ui.small(format!("Preview unavailable: {error}"));}
                if !self.asset_ui.mesh_view && settings.enabled {ui.label("Switch to 3D view to paint, or turn the projector Off.");}
            });
        self.workspace
            .regions
            .insert("asset-projector-header".into(), header.header_response.rect);
        if settings != tool.projector {
            self.cancel_drawing_for_brush_change();
            if let Err(error) =
                self.session
                    .update_brush_projector(tool.binding, tool.tool_generation, settings)
            {
                self.workspace.notice = error;
                return;
            }
        }
        if let Some(channel) = import {
            self.import_projector_image(set, layer, channel);
        }
    }
    fn import_projector_image(&mut self, set: u64, layer: u64, channel: Option<Channel>) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Image", &["png", "jpg", "jpeg", "webp", "tif", "tiff"])
            .pick_file()
        else {
            return;
        };
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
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
                stabilized::CommandCompletion::ProjectorImage {
                    set,
                    layer,
                    generation: tool.tool_generation,
                    channel,
                },
            )
        } else {
            self.asset_command_at("asset.image.import", params, &root)
                .and_then(|value| {
                    self.bind_projector_image(set, layer, tool.tool_generation, channel, &value)
                })
        };
        if let Err(error) = result {
            self.workspace.notice = error;
        }
    }
    pub(super) fn bind_projector_image(
        &mut self,
        set: u64,
        layer: u64,
        generation: u64,
        channel: Option<Channel>,
        value: &Value,
    ) -> Result<(), String> {
        let tool = self.session.brush_tool_snapshot(set, layer)?;
        if tool.tool_generation != generation {
            return Err("Image imported. The brush changed while importing; choose the image from the stencil/projection list.".into());
        }
        let image = value["resource"]
            .as_str()
            .ok_or("Imported image identity missing")?
            .to_owned();
        let mut settings = tool.projector;
        if let Some(channel) = channel {
            settings.images.insert(channel, image);
        } else {
            settings.stencil = Some(StencilSettings {
                image,
                ..Default::default()
            });
        }
        settings.enabled = true;
        self.cancel_drawing_for_brush_change();
        self.session
            .update_brush_projector(tool.binding, generation, settings)?;
        Ok(())
    }
    pub(super) fn draw_projector_overlay(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set: u64,
        rect: egui::Rect,
    ) {
        let settings = self
            .selected
            .and_then(|layer| self.session.brush_tool_snapshot(set, layer).ok())
            .map(|tool| tool.projector);
        let preview = &mut self.asset_ui.projector_preview;
        let source = settings
            .as_ref()
            .filter(|s| s.enabled && preview.visible)
            .and_then(|s| {
                s.stencil
                    .as_ref()
                    .map(|stencil| (stencil.image.clone(), Some(stencil.clone())))
                    .or_else(|| {
                        s.images
                            .get(&self.asset_ui.channel)
                            .or_else(|| s.images.values().next())
                            .map(|key| (key.clone(), None))
                    })
            });
        let key = source.as_ref().map(|(key, stencil)| {
            format!(
                "{}:{key}:{}:{stencil:?}",
                self.session.brush_document_epoch(),
                project.resources.contains_key(key)
            )
        });
        if preview.wanted != key {
            preview.worker.cancel();
            preview.wanted = key.clone();
            preview.texture = None;
            preview.pixels = None;
            preview.error = None;
        }
        if let Some((finished, result)) = preview.worker.poll()
            && Some(&finished) == key.as_ref()
        {
            match result {
                Ok(image) => {
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(image.size, &image.rgba);
                    preview.texture = Some((
                        image.key,
                        ui.ctx().load_texture(
                            "projector-overlay",
                            pixels.clone(),
                            egui::TextureOptions::LINEAR,
                        ),
                    ));
                    preview.pixels = Some(pixels);
                    preview.repeat = false;
                }
                Err(error) => preview.error = Some(error),
            }
        }
        let Some(settings) = settings.filter(|s| s.enabled && preview.visible) else {
            return;
        };
        if !preview.worker.busy()
            && preview.texture.is_none()
            && preview.error.is_none()
            && let (Some(key), Some((hash, stencil))) = (key, source)
        {
            if let Some(resource) = project.resources.get(&hash) {
                if let Err(error) = preview.worker.request(key, resource.clone(), stencil) {
                    preview.error = Some(error);
                }
            } else {
                preview.error = Some("Choose an available image or clear the projector.".into());
            }
        }
        if preview.worker.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        let Some((_, texture)) = &mut preview.texture else {
            return;
        };
        if preview.repeat != settings.repeat
            && let Some(pixels) = &preview.pixels
        {
            texture.set(
                pixels.clone(),
                egui::TextureOptions {
                    wrap_mode: if settings.repeat {
                        egui::TextureWrapMode::Repeat
                    } else {
                        egui::TextureWrapMode::ClampToEdge
                    },
                    ..egui::TextureOptions::LINEAR
                },
            );
            preview.repeat = settings.repeat;
        }
        let mut mesh = egui::Mesh::with_texture(texture.id());
        let (sin, cos) = settings.rotation_degrees.to_radians().sin_cos();
        for corner in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
            let (view_uv, image_uv) = if settings.repeat {
                (
                    corner,
                    settings.image_uv_unclipped(corner).unwrap_or(corner),
                )
            } else {
                let x = (corner[0] - 0.5) * settings.scale[0];
                let y = (corner[1] - 0.5) * settings.scale[1];
                (
                    [
                        cos * x - sin * y + 0.5 + settings.offset[0],
                        sin * x + cos * y + 0.5 + settings.offset[1],
                    ],
                    corner,
                )
            };
            mesh.vertices.push(egui::epaint::Vertex {
                pos: egui::pos2(
                    rect.left() + view_uv[0] * rect.width(),
                    rect.bottom() - view_uv[1] * rect.height(),
                ),
                uv: egui::pos2(image_uv[0], 1. - image_uv[1]),
                color: Color32::from_white_alpha((preview.opacity * 255.).round() as u8),
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter()
            .with_clip_rect(rect)
            .add(egui::Shape::mesh(mesh));
    }
}
