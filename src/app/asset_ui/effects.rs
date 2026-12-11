//! Selected-instance properties; widget drafts never change authored effects.
use super::*;
mod mesh_generators;
use crate::asset::effects::{
    CurveInterpolation, EffectOperation, EffectScope, LayerEffect, MAX_CURVE_POINTS, MAX_EFFECTS,
    MaskCombine, MaskSource,
};

fn first_mask_source(project: &crate::asset::AssetProject) -> Option<MaskSource> {
    project
        .selections
        .first()
        .map(|s| MaskSource::Selection { selection_id: s.id })
        .or_else(|| {
            project
                .resources
                .iter()
                .find(|(_, r)| {
                    !r.bytes.starts_with(crate::asset::sampling::MAGIC)
                        && !crate::asset::mesh_maps::is_blob(&r.bytes)
                })
                .map(|(key, _)| MaskSource::Image { image: key.clone() })
        })
}

fn radius_controls(
    ui: &mut egui::Ui,
    regions: &mut BTreeMap<String, egui::Rect>,
    prefix: &str,
    radius: &mut [f32; 2],
    resolution: [u32; 2],
    warp: bool,
) {
    for axis in 0..2 {
        let mut pixels = radius[axis] * resolution[axis] as f32;
        let label = match (warp, axis) {
            (true, 0) => "Horizontal warp (texels)",
            (true, _) => "Vertical warp (texels)",
            (false, 0) => "Horizontal radius (texels)",
            _ => "Vertical radius (texels)",
        };
        let response = ui.add(
            egui::Slider::new(
                &mut pixels,
                0. ..=crate::asset::effects::MAX_RADIUS_UV * resolution[axis] as f32,
            )
            .text(label),
        );
        if response.changed() {
            radius[axis] = pixels / resolution[axis] as f32;
        }
        regions.insert(format!("{prefix}-radius-{axis}"), response.rect);
    }
    ui.small("Scales with the texture. Edges clamp to the nearest texel.");
}

fn warp_controls(
    ui: &mut egui::Ui,
    regions: &mut BTreeMap<String, egui::Rect>,
    prefix: &str,
    image: &mut Option<String>,
    frequency: &mut f32,
    seed: &mut u32,
    project: &crate::asset::AssetProject,
) {
    let label = image
        .as_ref()
        .and_then(|key| project.resources.get(key))
        .map_or("Procedural noise", |image| image.name.as_str());
    let response = egui::ComboBox::from_id_salt((prefix, "warp-image"))
        .selected_text(label)
        .show_ui(ui, |ui| {
            let response = ui.selectable_value(image, None, "Procedural noise");
            regions.insert(format!("{prefix}-warp-noise"), response.rect);
            for (key, resource) in &project.resources {
                if resource.bytes.starts_with(crate::asset::sampling::MAGIC)
                    || crate::asset::mesh_maps::is_blob(&resource.bytes)
                {
                    continue;
                }
                let response = ui.selectable_value(image, Some(key.clone()), &resource.name);
                regions.insert(format!("{prefix}-warp-image-{key}"), response.rect);
            }
        });
    regions.insert(format!("{prefix}-warp-image"), response.response.rect);
    if image.is_none() {
        let response = ui.add(
            egui::Slider::new(frequency, 1. ..=256.)
                .logarithmic(true)
                .text("Noise repeats"),
        );
        regions.insert(format!("{prefix}-warp-frequency"), response.rect);
        ui.horizontal(|ui| {
            ui.label("Variation");
            let response = ui.add(egui::DragValue::new(seed));
            regions.insert(format!("{prefix}-warp-seed"), response.rect);
        });
    } else {
        ui.small("Red / green drive U / V; 0.5 is no displacement.");
    }
}

fn source_controls(
    ui: &mut egui::Ui,
    regions: &mut BTreeMap<String, egui::Rect>,
    prefix: &str,
    source: &mut MaskSource,
    project: &crate::asset::AssetProject,
) {
    let label = match source {
        MaskSource::Selection { selection_id } => project
            .selections
            .iter()
            .find(|s| s.id == *selection_id)
            .map_or("Choose a source", |s| s.name.as_str()),
        MaskSource::Image { image } => project
            .resources
            .get(image)
            .map_or("Choose a source", |r| r.name.as_str()),
        MaskSource::MeshGenerator { generator } => generator.label(),
    }
    .to_owned();
    let response = egui::ComboBox::from_id_salt((prefix, "source"))
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.label("Mesh-aware masks");
            for generator in crate::asset::mesh_generators::Generator::defaults() {
                let key = generator.key();
                let label = generator.label();
                let response =
                    ui.selectable_value(source, MaskSource::MeshGenerator { generator }, label);
                regions.insert(format!("{prefix}-source-{key}"), response.rect);
            }
            ui.separator();
            ui.label("Saved selections");
            for selection in &project.selections {
                let response = ui.selectable_value(
                    source,
                    MaskSource::Selection {
                        selection_id: selection.id,
                    },
                    &selection.name,
                );
                regions.insert(
                    format!("{prefix}-source-selection-{}", selection.id),
                    response.rect,
                );
            }
            ui.separator();
            ui.label("Embedded mask images (red channel)");
            for (key, image) in &project.resources {
                if image.bytes.starts_with(crate::asset::sampling::MAGIC)
                    || crate::asset::mesh_maps::is_blob(&image.bytes)
                {
                    continue;
                }
                let response = ui.selectable_value(
                    source,
                    MaskSource::Image { image: key.clone() },
                    &image.name,
                );
                regions.insert(format!("{prefix}-source-image-{key}"), response.rect);
            }
        });
    regions.insert(format!("{prefix}-source"), response.response.rect);
    if let MaskSource::MeshGenerator { generator } = source {
        mesh_generators::controls(ui, regions, prefix, generator);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Binding {
    epoch: u64,
    set: u64,
    layer: u64,
    scope: EffectScope,
    id: u64,
}
struct Draft {
    binding: Binding,
    source: LayerEffect,
    value: LayerEffect,
    curve_point: usize,
}
impl Draft {
    fn new(binding: Binding, source: &LayerEffect) -> Self {
        Self {
            binding,
            source: source.clone(),
            value: source.clone(),
            curve_point: 0,
        }
    }
    fn reconcile(&mut self, binding: Binding, source: &LayerEffect) {
        if self.binding != binding || self.source != *source {
            *self = Self::new(binding, source);
        }
    }
}
#[derive(Default)]
pub(super) struct EffectUi {
    selection: Option<(u64, u64, EffectScope, u64)>,
    draft: Option<Draft>,
}
impl EffectUi {
    fn select(&mut self, set: u64, layer: u64, scope: EffectScope, id: u64) {
        let next = Some((set, layer, scope, id));
        if self.selection != next {
            self.selection = next;
            self.draft = None;
        }
    }
}
fn key(scope: EffectScope) -> &'static str {
    match scope {
        EffectScope::Mask => "mask",
        EffectScope::Content => "content",
    }
}
fn drag(
    ui: &mut egui::Ui,
    regions: &mut std::collections::BTreeMap<String, egui::Rect>,
    prefix: &str,
    name: &str,
    label: &str,
    value: &mut f32,
    speed: f64,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        let response = ui.add(egui::DragValue::new(value).speed(speed).max_decimals(8));
        regions.insert(format!("{prefix}-{name}"), response.rect);
    });
}
fn curve_controls(
    ui: &mut egui::Ui,
    regions: &mut std::collections::BTreeMap<String, egui::Rect>,
    prefix: &str,
    points: &mut Vec<[f32; 2]>,
    mode: &mut CurveInterpolation,
    selected: &mut usize,
    scope: EffectScope,
) {
    if points.len() < 2 {
        ui.colored_label(
            Color32::YELLOW,
            "Reset this draft to restore valid curve points.",
        );
        return;
    }
    *selected = (*selected).min(points.len() - 1);
    let finite = points.iter().flatten().all(|v| v.is_finite());
    let (mut low, mut high) = ([0., 0.], [1., 1.]);
    if finite && scope == EffectScope::Content {
        low = [f32::INFINITY; 2];
        high = [f32::NEG_INFINITY; 2];
        for point in points.iter() {
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        for axis in 0..2 {
            if high[axis] - low[axis] < 1e-9 {
                low[axis] -= 0.5;
                high[axis] += 0.5;
            }
        }
    }
    let (outer, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(120.), 140.),
        Sense::click_and_drag(),
    );
    regions.insert(format!("{prefix}-curve-canvas"), outer);
    let plot = outer.shrink(8.);
    let painter = ui.painter_at(outer);
    let screen = |point: [f32; 2]| {
        egui::pos2(
            plot.left() + (point[0] - low[0]) / (high[0] - low[0]) * plot.width(),
            plot.bottom() - (point[1] - low[1]) / (high[1] - low[1]) * plot.height(),
        )
    };
    for index in 0..=4 {
        let t = index as f32 / 4.;
        let color = ui.visuals().widgets.noninteractive.bg_stroke.color;
        painter.line_segment(
            [
                egui::pos2(plot.left() + t * plot.width(), plot.top()),
                egui::pos2(plot.left() + t * plot.width(), plot.bottom()),
            ],
            egui::Stroke::new(1_f32, color),
        );
        painter.line_segment(
            [
                egui::pos2(plot.left(), plot.top() + t * plot.height()),
                egui::pos2(plot.right(), plot.top() + t * plot.height()),
            ],
            egui::Stroke::new(1_f32, color),
        );
    }
    if let Some(pointer) = response.interact_pointer_pos() {
        if (response.clicked() || response.drag_started()) && finite {
            *selected = (0..points.len())
                .min_by(|&a, &b| {
                    screen(points[a])
                        .distance_sq(pointer)
                        .total_cmp(&screen(points[b]).distance_sq(pointer))
                })
                .unwrap();
        }
        if response.dragged() && finite {
            let x = low[0]
                + ((pointer.x - plot.left()) / plot.width()).clamp(0., 1.) * (high[0] - low[0]);
            let y = low[1]
                + ((plot.bottom() - pointer.y) / plot.height()).clamp(0., 1.) * (high[1] - low[1]);
            let index = *selected;
            let gap = ((high[0] - low[0]) * 1e-4).max(1e-9);
            if index > 0 && index + 1 < points.len() {
                let left = points[index - 1][0] + gap;
                let right = points[index + 1][0] - gap;
                if left <= right {
                    points[index][0] = x.clamp(left, right);
                }
            }
            points[index][1] = y;
        }
    }
    let preview = crate::asset::effects::curve_preview(points, *mode, 65);
    if preview.len() > 1 {
        painter.add(egui::Shape::line(
            preview.into_iter().map(screen).collect(),
            egui::Stroke::new(1.5_f32, Color32::LIGHT_BLUE),
        ));
    }
    for (index, point) in points.iter().enumerate() {
        if point.iter().all(|v| v.is_finite()) {
            painter.circle_filled(
                screen(*point),
                4.,
                if index == *selected {
                    Color32::CYAN
                } else {
                    Color32::WHITE
                },
            );
        }
    }
    ui.horizontal(|ui| {
        let interpolation = egui::ComboBox::from_id_salt((prefix, "interpolation"))
            .selected_text(if *mode == CurveInterpolation::Smooth {
                "Smooth"
            } else {
                "Straight segments"
            })
            .show_ui(ui, |ui| {
                for (value, label, key) in [
                    (CurveInterpolation::Smooth, "Smooth", "smooth"),
                    (CurveInterpolation::Linear, "Straight segments", "linear"),
                ] {
                    let response = ui.selectable_value(mode, value, label);
                    regions.insert(format!("{prefix}-curve-{key}"), response.rect);
                }
            });
        regions.insert(
            format!("{prefix}-curve-interpolation"),
            interpolation.response.rect,
        );
        let index = (*selected).min(points.len() - 2);
        let can_add = finite
            && points.len() < MAX_CURVE_POINTS
            && points[index + 1][0] - points[index][0] >= 2e-9;
        let add = ui.add_enabled(can_add, egui::Button::new("Add point"));
        regions.insert(format!("{prefix}-curve-add"), add.rect);
        if add.clicked() {
            let x = points[index][0] + (points[index + 1][0] - points[index][0]) * 0.5;
            let y = EffectOperation::Curves {
                points: points.clone(),
                interpolation: *mode,
            }
            .sample(x);
            points.insert(index + 1, [x, y]);
            *selected = index + 1;
        }
        let remove = ui.add_enabled(points.len() > 2, egui::Button::new("Remove point"));
        regions.insert(format!("{prefix}-curve-remove"), remove.rect);
        if remove.clicked() {
            points.remove(*selected);
            *selected = (*selected).min(points.len() - 1);
        }
    });
    ui.label(format!("Point {} of {}", *selected + 1, points.len()));
    drag(
        ui,
        regions,
        prefix,
        "curve-x",
        "Input",
        &mut points[*selected][0],
        f64::from((high[0] - low[0]) / 200.),
    );
    drag(
        ui,
        regions,
        prefix,
        "curve-y",
        "Output",
        &mut points[*selected][1],
        f64::from((high[1] - low[1]) / 200.),
    );
}

impl Workbench {
    pub(super) fn add_owned_filter(
        &mut self,
        set: u64,
        layer: u64,
        scope: EffectScope,
        mut operation: EffectOperation,
    ) {
        if let EffectOperation::Combine {
            source: source @ MaskSource::Selection { selection_id: 0 },
            ..
        } = &mut operation
        {
            let Some(initial) = self
                .session
                .document
                .asset
                .as_ref()
                .and_then(|project| first_mask_source(project))
            else {
                self.workspace.notice =
                    "Save a face selection or import a mask image before combining sources.".into();
                return;
            };
            *source = initial;
        }
        if let EffectOperation::Blur { radius_uv }
        | EffectOperation::Dilate { radius_uv }
        | EffectOperation::Erode { radius_uv }
        | EffectOperation::Sharpen { radius_uv, .. }
        | EffectOperation::Warp {
            displacement_uv: radius_uv,
            ..
        } = &mut operation
            && let Some(resolution) = self
                .session
                .document
                .asset
                .as_ref()
                .and_then(|project| project.texture_set(set).ok())
                .map(|set| set.resolution)
        {
            *radius_uv =
                resolution.map(|v| (4. / v as f32).min(crate::asset::effects::MAX_RADIUS_UV));
        }
        if scope == EffectScope::Content
            && operation.radius_uv().is_some()
            && self
                .session
                .document
                .asset
                .as_ref()
                .and_then(|project| project.layer(set, layer).ok())
                .is_some_and(|layer| {
                    matches!(
                        layer.operation,
                        MaterialOperation::Group | MaterialOperation::Adjustment { .. }
                    )
                })
        {
            self.workspace.notice =
                "Choose a Fill, Paint or Projection layer for spatial content filters.".into();
            return;
        }
        let channel = if scope == EffectScope::Mask
            || (matches!(operation, EffectOperation::Hsl { .. })
                && !matches!(
                    self.asset_ui.channel,
                    Channel::BaseColor | Channel::Emission
                )) {
            Channel::BaseColor
        } else {
            self.asset_ui.channel
        };
        if channel == Channel::Normal {
            self.workspace.notice =
                "Tone filters work on colour or scalar channels. Choose one before adding a filter.".into();
            return;
        }
        self.asset_ui.effect_ui.select(set, layer, scope, 0);
        self.asset_command(
            "asset.effect.add",
            json!({"texture_set_id":set,"layer_id":layer,"scope":scope,
            "channels":[channel],"operation":operation}),
        );
    }

    /// Returns true when an authored command was dispatched, so callers avoid
    /// submitting an older whole-layer draft later in this same UI frame.
    pub(super) fn layer_effect_controls(
        &mut self,
        ui: &mut egui::Ui,
        set: u64,
        layer: &crate::asset::MaterialLayer,
        scope: EffectScope,
    ) -> bool {
        let effects = scope.get(layer);
        let token = key(scope);
        let prefix = format!("asset-effect-{token}");
        let pending = self.asset_ui.pending_command.is_some();
        let requested_focus = !pending
            && !effects.is_empty()
            && self.asset_ui.effect_ui.selection == Some((set, layer.id, scope, 0));
        let mut request = None;
        let mut add = None;
        let title = if scope == EffectScope::Mask {
            "Mask effects"
        } else {
            "Content effects"
        };
        let section = egui::CollapsingHeader::new(title)
            .id_salt((set, layer.id, token))
            .default_open(true)
            .show(ui, |ui| {
                let add_button = ui
                    .add_enabled_ui(!pending && effects.len() < MAX_EFFECTS, |ui| {
                        ui.menu_button("Add filter", |ui| {
                            for operation in EffectOperation::defaults(scope) {
                                let response = ui.button(operation.label());
                                self.workspace.regions.insert(
                                    format!("{prefix}-add-{}", operation.key()),
                                    response.rect,
                                );
                                if response.clicked() {
                                    add = Some(operation);
                                    ui.close();
                                }
                            }
                        })
                    })
                    .inner;
                self.workspace
                    .regions
                    .insert(format!("{prefix}-add"), add_button.response.rect);
                if effects.is_empty() {
                    ui.small("Add a filter to adjust this layer's values.");
                    return;
                }
                let current = self.asset_ui.effect_ui.selection;
                if !pending
                    && (current.is_none()
                        || current.is_some_and(|(owner_set, owner_layer, owner_scope, id)| {
                            owner_set != set
                                || owner_layer != layer.id
                                || (owner_scope == scope
                                    && !effects.iter().any(|effect| effect.id == id))
                        }))
                {
                    self.asset_ui.effect_ui.select(
                        set,
                        layer.id,
                        scope,
                        effects.last().unwrap().id,
                    );
                }
                for effect in effects.iter().rev() {
                    let selected = self.asset_ui.effect_ui.selection
                        == Some((set, layer.id, scope, effect.id));
                    let name = if effect.enabled {
                        effect.name.clone()
                    } else {
                        format!("{} (off)", effect.name)
                    };
                    let row = ui
                        .add_enabled_ui(!pending, |ui| ui.selectable_label(selected, name))
                        .inner;
                    self.workspace
                        .regions
                        .insert(format!("{prefix}-row-{}", effect.id), row.rect);
                    if row.clicked() {
                        self.asset_ui
                            .effect_ui
                            .select(set, layer.id, scope, effect.id);
                    }
                }
                let Some((owner_set, owner_layer, owner_scope, id)) =
                    self.asset_ui.effect_ui.selection
                else {
                    return;
                };
                if owner_set != set || owner_layer != layer.id || owner_scope != scope {
                    return;
                }
                let Some((index, source)) = effects
                    .iter()
                    .enumerate()
                    .find(|(_, effect)| effect.id == id)
                else {
                    return;
                };
                let target =
                    json!({"texture_set_id":set,"layer_id":layer.id,"scope":scope,"effect_id":id});
                ui.horizontal_wrapped(|ui| {
                    for (name, label, enabled) in [
                        ("up", "Up", index + 1 < effects.len()),
                        ("down", "Down", index > 0),
                        ("duplicate", "Duplicate", effects.len() < MAX_EFFECTS),
                        ("remove", "Remove", true),
                    ] {
                        let response =
                            ui.add_enabled(!pending && enabled, egui::Button::new(label));
                        self.workspace
                            .regions
                            .insert(format!("{prefix}-{name}"), response.rect);
                        if response.clicked() {
                            let mut params = target.clone();
                            let method = match name {
                                "up" => {
                                    params["destination"] = json!(index + 1);
                                    "asset.effect.move"
                                }
                                "down" => {
                                    params["destination"] = json!(index - 1);
                                    "asset.effect.move"
                                }
                                "duplicate" => {
                                    self.asset_ui.effect_ui.select(set, layer.id, scope, 0);
                                    "asset.effect.duplicate"
                                }
                                _ => {
                                    self.asset_ui.effect_ui.draft = None;
                                    "asset.effect.remove"
                                }
                            };
                            request = Some((method, params));
                        }
                    }
                });
                let binding = Binding {
                    epoch: self.session.brush_document_epoch(),
                    set,
                    layer: layer.id,
                    scope,
                    id,
                };
                let mut draft = self
                    .asset_ui
                    .effect_ui
                    .draft
                    .take()
                    .unwrap_or_else(|| Draft::new(binding, source));
                draft.reconcile(binding, source);
                let previous = draft.value.clone();
                ui.add_enabled_ui(!pending, |ui| {
                    let name =
                        ui.add(egui::TextEdit::singleline(&mut draft.value.name).char_limit(128));
                    self.workspace
                        .regions
                        .insert(format!("{prefix}-name"), name.rect);
                    let enabled = ui.checkbox(&mut draft.value.enabled, "Enable effect");
                    self.workspace
                        .regions
                        .insert(format!("{prefix}-enabled"), enabled.rect);
                    let strength = ui.add(
                        egui::Slider::new(&mut draft.value.opacity, 0. ..=1.).text("Strength"),
                    );
                    self.workspace
                        .regions
                        .insert(format!("{prefix}-opacity"), strength.rect);
                    if scope == EffectScope::Content {
                        let channels =
                            egui::ComboBox::from_id_salt(("effect-channels", set, layer.id, id))
                                .selected_text("Affected channels")
                                .show_ui(ui, |ui| {
                                    for channel in Channel::ALL.into_iter().filter(|channel| {
                                        *channel != Channel::Normal
                                            && (!matches!(
                                                draft.value.operation,
                                                EffectOperation::Hsl { .. }
                                            ) || matches!(
                                                channel,
                                                Channel::BaseColor | Channel::Emission
                                            ))
                                    }) {
                                        let mut enabled = draft.value.channels.contains(&channel);
                                        let label = match channel {
                                            Channel::BaseColor => "Base color",
                                            Channel::Roughness => "Roughness",
                                            Channel::Metallic => "Metallic",
                                            Channel::Normal => "Normal",
                                            Channel::Height => "Height",
                                            Channel::Occlusion => "Occlusion",
                                            Channel::Emission => "Emission",
                                            Channel::Opacity => "Opacity",
                                        };
                                        let response = ui.checkbox(&mut enabled, label);
                                        self.workspace.regions.insert(
                                            format!("{prefix}-channel-{}", channel.key()),
                                            response.rect,
                                        );
                                        if response.changed() {
                                            if enabled {
                                                draft.value.channels.insert(channel);
                                            } else {
                                                draft.value.channels.remove(&channel);
                                            }
                                        }
                                    }
                                });
                        self.workspace
                            .regions
                            .insert(format!("{prefix}-channels"), channels.response.rect);
                    }
                    let speed = if scope == EffectScope::Content
                        && draft.value.channels.contains(&Channel::Height)
                    {
                        0.0001
                    } else {
                        0.005
                    };
                    let old_kind = draft.value.operation.key();
                    let mut kind = old_kind;
                    let choice = egui::ComboBox::from_id_salt(("effect-type", set, layer.id, id))
                        .selected_text(draft.value.operation.label())
                        .show_ui(ui, |ui| {
                            for operation in EffectOperation::defaults(scope) {
                                let response = ui.selectable_value(
                                    &mut kind,
                                    operation.key(),
                                    operation.label(),
                                );
                                self.workspace.regions.insert(
                                    format!("{prefix}-type-{}", operation.key()),
                                    response.rect,
                                );
                            }
                        });
                    self.workspace
                        .regions
                        .insert(format!("{prefix}-type"), choice.response.rect);
                    if kind != old_kind {
                        let operation = EffectOperation::defaults(scope)
                            .into_iter()
                            .find(|operation| operation.key() == kind)
                            .unwrap();
                        if draft.value.name == draft.value.operation.label() {
                            draft.value.name = operation.label().into();
                        }
                        draft.value.operation = operation;
                        if let EffectOperation::Combine { source:source @ MaskSource::Selection {selection_id:0}, .. } = &mut draft.value.operation
                            && let Some(initial) = self.session.document.asset.as_ref().and_then(|project| first_mask_source(project)) {
                            *source = initial;
                        }
                        if matches!(draft.value.operation, EffectOperation::Hsl { .. }) {
                            draft
                                .value
                                .channels
                                .retain(|c| matches!(c, Channel::BaseColor | Channel::Emission));
                            if draft.value.channels.is_empty() {
                                draft.value.channels.insert(Channel::BaseColor);
                            }
                        }
                        draft.curve_point = 0;
                    }
                    match &mut draft.value.operation {
                        EffectOperation::Blur { radius_uv } | EffectOperation::Dilate { radius_uv } | EffectOperation::Erode { radius_uv } => {
                            let resolution = self.session.document.asset.as_ref().and_then(|project|project.texture_set(set).ok()).map_or([1024;2],|set|set.resolution);
                            radius_controls(ui,&mut self.workspace.regions,&prefix,radius_uv,resolution,false);
                        }
                        EffectOperation::Sharpen {radius_uv,amount} => {
                            let resolution=self.session.document.asset.as_ref().and_then(|project|project.texture_set(set).ok()).map_or([1024;2],|set|set.resolution);
                            radius_controls(ui,&mut self.workspace.regions,&prefix,radius_uv,resolution,false);
                            let response=ui.add(egui::Slider::new(amount,0. ..=16.).text("Sharpen amount"));
                            self.workspace.regions.insert(format!("{prefix}-sharpen-amount"),response.rect);
                        }
                        EffectOperation::Warp {displacement_uv,frequency,seed,image} => {
                            if let Some(project)=&self.session.document.asset {
                                let resolution=project.texture_set(set).map_or([1024;2],|set|set.resolution);
                                radius_controls(ui,&mut self.workspace.regions,&prefix,displacement_uv,resolution,true);
                                warp_controls(ui,&mut self.workspace.regions,&prefix,image,frequency,seed,project);
                            }
                        }
                        EffectOperation::Combine { source, mode, inverted } => {
                            if let Some(project) = &self.session.document.asset {
                                source_controls(ui, &mut self.workspace.regions, &prefix, source, project);
                            }
                            let response = egui::ComboBox::from_id_salt((&prefix,"combine-mode"))
                                .selected_text(mode.label()).show_ui(ui, |ui| {
                                    for option in MaskCombine::ALL {
                                        let response = ui.selectable_value(mode, option, option.label());
                                        self.workspace.regions.insert(format!("{prefix}-combine-mode-{}",option as u8),response.rect);
                                    }
                                });
                            self.workspace.regions.insert(format!("{prefix}-combine-mode"),response.response.rect);
                            let response = ui.checkbox(inverted, "Invert source");
                            self.workspace.regions.insert(format!("{prefix}-source-inverted"),response.rect);
                            ui.small("Uses destination mesh maps, a saved selection or an embedded image. Reordering changes the result.");
                        }
                        EffectOperation::Contrast {
                            contrast,
                            pivot,
                            brightness,
                        } => {
                            let response =
                                ui.add(egui::Slider::new(contrast, 0. ..=16.).text("Contrast"));
                            self.workspace
                                .regions
                                .insert(format!("{prefix}-contrast"), response.rect);
                            drag(
                                ui,
                                &mut self.workspace.regions,
                                &prefix,
                                "pivot",
                                "Contrast midpoint",
                                pivot,
                                speed,
                            );
                            drag(
                                ui,
                                &mut self.workspace.regions,
                                &prefix,
                                "brightness",
                                "Brightness",
                                brightness,
                                speed,
                            );
                        }
                        EffectOperation::Hsl {
                            hue_degrees,
                            saturation,
                            lightness,
                        } => {
                            for (key, label, value, range) in [
                                ("hue", "Hue (degrees)", hue_degrees, -180. ..=180.),
                                ("saturation", "Saturation", saturation, 0. ..=4.),
                                ("lightness", "Lightness", lightness, -1. ..=1.),
                            ] {
                                let response = ui.add(egui::Slider::new(value, range).text(label));
                                self.workspace
                                    .regions
                                    .insert(format!("{prefix}-{key}"), response.rect);
                            }
                            ui.small("Adjusts linear RGB colour in the 0–1 range.");
                        }
                        EffectOperation::Curves {
                            points,
                            interpolation,
                        } => curve_controls(
                            ui,
                            &mut self.workspace.regions,
                            &prefix,
                            points,
                            interpolation,
                            &mut draft.curve_point,
                            scope,
                        ),
                        EffectOperation::Levels {
                            input,
                            gamma,
                            output,
                        } => {
                            drag(
                                ui,
                                &mut self.workspace.regions,
                                &prefix,
                                "input-black",
                                "Black point",
                                &mut input[0],
                                speed,
                            );
                            drag(
                                ui,
                                &mut self.workspace.regions,
                                &prefix,
                                "input-white",
                                "White point",
                                &mut input[1],
                                speed,
                            );
                            let response = ui.add(
                                egui::Slider::new(gamma, 0.01..=100.)
                                    .logarithmic(true)
                                    .text("Midtones"),
                            );
                            self.workspace
                                .regions
                                .insert(format!("{prefix}-gamma"), response.rect);
                            drag(
                                ui,
                                &mut self.workspace.regions,
                                &prefix,
                                "output-black",
                                "Output black",
                                &mut output[0],
                                speed,
                            );
                            drag(
                                ui,
                                &mut self.workspace.regions,
                                &prefix,
                                "output-white",
                                "Output white",
                                &mut output[1],
                                speed,
                            );
                        }
                    }
                    if draft.value.channels.contains(&Channel::Height)
                        && scope == EffectScope::Content
                    {
                        ui.small("Height values are metres. Colour values are linear.");
                    }
                    let error = draft.value.validate(scope).and_then(|_|draft.value.operation.validate_layer(scope,&layer.operation)).and_then(|_| self.session.document.asset.as_ref()
                        .map_or(Ok(()), |project| if matches!(&draft.value.operation,EffectOperation::Combine {source:MaskSource::MeshGenerator{..},..}) {Ok(())} else {draft.value.operation.validate_sources(project)})).err();
                    if let Some(error) = &error {
                        ui.colored_label(Color32::YELLOW, error);
                    }
                    ui.horizontal(|ui| {
                        let apply = ui.add_enabled(
                            error.is_none() && draft.value != draft.source,
                            egui::Button::new("Apply effect"),
                        );
                        self.workspace
                            .regions
                            .insert(format!("{prefix}-apply"), apply.rect);
                        if apply.clicked() && request.is_none() {
                            let mut params = target.clone();
                            for (name, value) in serde_json::to_value(&draft.value)
                                .unwrap()
                                .as_object()
                                .unwrap()
                            {
                                if name != "id" {
                                    params[name] = value.clone();
                                }
                            }
                            request = Some(("asset.effect.update", params));
                        }
                        let reset = ui.button("Reset draft");
                        self.workspace
                            .regions
                            .insert(format!("{prefix}-reset"), reset.rect);
                        if reset.clicked() {
                            draft.value = draft.source.clone();
                        }
                    });
                    ui.small(
                        "Adjust the draft, then Apply. Undo restores the previous effect values.",
                    );
                });
                if previous != draft.value && ui.input(|input| input.pointer.primary_down()) {
                    self.asset_ui.set_live_property(live_paint::LiveProperty {
                        revision: self.session.revision, set, layer: layer.id,
                        value: live_paint::PropertyValue::Filter(scope, draft.value.clone()),
                    });
                }
                self.asset_ui.effect_ui.draft = Some(draft);
            });
        self.workspace
            .regions
            .insert(format!("{prefix}-section"), section.header_response.rect);
        if requested_focus {
            section.header_response.scroll_to_me(Some(egui::Align::Min));
        }
        if let Some(operation) = add {
            self.add_owned_filter(set, layer.id, scope, operation);
            return true;
        }
        if let Some((method, params)) = request {
            self.asset_command(method, params);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_handle_drag_only_updates_the_bound_unapplied_draft() {
        fn frame(app: &mut Workbench, ctx: &egui::Context, events: Vec<egui::Event>) {
            let project = app.session.document.asset.as_ref().unwrap().clone();
            let input = egui::RawInput {
                focused: true,
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400., 1000.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.layer_effect_controls(
                        ui,
                        1,
                        project.layer(1, 2).unwrap(),
                        EffectScope::Content,
                    );
                });
            });
        }
        let mut app = Workbench::demo().unwrap();
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "curve UI",
        )
        .unwrap();
        let mut project = crate::asset::AssetProject::new(mesh, [8, 8]).unwrap();
        let mut layer = crate::asset::MaterialLayer::new(2, "Material", MaterialOperation::Fill);
        layer.effects.push(LayerEffect::new(
            3,
            EffectOperation::Curves {
                points: vec![[0., 0.], [0.5, 0.25], [1., 1.]],
                interpolation: CurveInterpolation::Linear,
            },
        ));
        project.texture_sets[0].layers.push(layer);
        app.session.document.set_asset(project).unwrap();
        let before = app.session.document.clone();
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        let plot = app.workspace.regions["asset-effect-content-curve-canvas"].shrink(8.);
        let start = egui::pos2(plot.center().x, plot.bottom() - plot.height() * 0.25);
        let end = egui::pos2(plot.left() + plot.width() * 0.6, plot.center().y);
        frame(
            &mut app,
            &ctx,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        frame(&mut app, &ctx, vec![egui::Event::PointerMoved(end)]);
        frame(
            &mut app,
            &ctx,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        let draft = &app.asset_ui.effect_ui.draft.as_ref().unwrap().value;
        let EffectOperation::Curves { points, .. } = &draft.operation else {
            panic!("curve")
        };
        assert!(
            (points[1][0] - 0.6).abs() < 0.02 && (points[1][1] - 0.5).abs() < 0.02,
            "{points:?}"
        );
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.history.counts(), history);
    }

    #[test]
    fn switching_effect_or_document_discards_unapplied_values_without_changing_sources() {
        let source = LayerEffect::new(
            3,
            EffectOperation::Levels {
                input: [0., 1.],
                gamma: 1.,
                output: [0., 1.],
            },
        );
        let binding = Binding {
            epoch: 1,
            set: 1,
            layer: 2,
            scope: EffectScope::Content,
            id: 3,
        };
        let mut draft = Draft::new(binding, &source);
        draft.value.opacity = 0.5;
        draft.reconcile(binding, &source);
        assert_eq!(draft.value.opacity, 0.5);
        assert_eq!(source.opacity, 1.);
        draft.reconcile(
            Binding {
                epoch: 2,
                ..binding
            },
            &source,
        );
        assert_eq!(draft.value.opacity, 1.);
        draft.value.opacity = 0.25;
        let mut other = source.clone();
        other.id = 4;
        other.opacity = 0.75;
        draft.reconcile(Binding { id: 4, ..binding }, &other);
        assert_eq!(draft.value, other);
        assert_eq!(source.opacity, 1.);
    }

    #[test]
    fn drawing_spatial_controls_keeps_authored_uv_radii_and_history_unchanged() {
        for operation in [
            EffectOperation::Blur {
                radius_uv: [0.011, 0.021],
            },
            EffectOperation::Sharpen {
                radius_uv: [0.012, 0.022],
                amount: 0.7,
            },
            EffectOperation::Warp {
                displacement_uv: [0.013, 0.023],
                frequency: 12.,
                seed: u32::MAX,
                image: None,
            },
        ] {
            let mut app = Workbench::demo().unwrap();
            let mesh = crate::asset::mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "spatial UI",
            )
            .unwrap();
            let mut project = crate::asset::AssetProject::new(mesh, [256, 128]).unwrap();
            let mut layer =
                crate::asset::MaterialLayer::new(2, "Material", MaterialOperation::Fill);
            layer.effects.push(LayerEffect::new(3, operation.clone()));
            project.texture_sets[0].layers.push(layer);
            app.session.document.set_asset(project).unwrap();
            let before = app.session.document.clone();
            let history = app.session.history.counts();
            let ctx = egui::Context::default();
            for _ in 0..2 {
                let project = app.session.document.asset.as_ref().unwrap().clone();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(600., 1000.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            assert!(!app.layer_effect_controls(
                                ui,
                                1,
                                project.layer(1, 2).unwrap(),
                                EffectScope::Content
                            ));
                        });
                    },
                );
                assert_eq!(
                    app.asset_ui
                        .effect_ui
                        .draft
                        .as_ref()
                        .unwrap()
                        .value
                        .operation,
                    operation
                );
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.history.counts(), history);
            }
            assert!(
                app.workspace
                    .regions
                    .contains_key("asset-effect-content-radius-0")
            );
        }
    }

    #[test]
    fn drawing_levels_properties_and_retaining_a_draft_leaves_authored_state_and_history_unchanged()
    {
        let mut app = Workbench::demo().unwrap();
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "levels UI",
        )
        .unwrap();
        let mut project = crate::asset::AssetProject::new(mesh, [8, 8]).unwrap();
        let mut layer = crate::asset::MaterialLayer::new(2, "Material", MaterialOperation::Fill);
        layer.effects.push(LayerEffect::new(
            3,
            EffectOperation::Levels {
                input: [0., 1.],
                gamma: 1.,
                output: [0., 1.],
            },
        ));
        project.texture_sets[0].layers.push(layer);
        app.session.document.set_asset(project).unwrap();
        let before = app.session.document.clone();
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for frame in 0..2 {
            let project = app.session.document.asset.as_ref().unwrap().clone();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400., 1000.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!app.layer_effect_controls(
                        ui,
                        1,
                        project.layer(1, 2).unwrap(),
                        EffectScope::Content
                    ));
                });
            });
            assert_eq!(app.session.document, before);
            assert_eq!(app.session.history.counts(), history);
            if frame == 0 {
                app.asset_ui.effect_ui.draft.as_mut().unwrap().value.opacity = 0.4;
            }
        }
        assert_eq!(
            app.asset_ui.effect_ui.draft.as_ref().unwrap().value.opacity,
            0.4
        );
        assert!(
            app.workspace
                .regions
                .contains_key("asset-effect-content-gamma")
        );
    }
}
