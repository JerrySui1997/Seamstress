use super::*;
use crate::asset::{ChannelMixing, MaterialLayer, NormalBlend};

impl Workbench {
    /// Draw directly from the selected layer; only intentional changes author data.
    pub(super) fn asset_channel_mixing(
        &mut self,
        ui: &mut egui::Ui,
        layer: &MaterialLayer,
    ) -> Option<BTreeMap<Channel, ChannelMixing>> {
        let mut changed = None;
        let header = egui::CollapsingHeader::new("Per-channel mixing")
            .id_salt(("asset-channel-mixing",layer.id)).show(ui,|ui| {
            let combo = egui::ComboBox::from_id_salt("asset-mixing-channel")
                .selected_text(channel_label(self.asset_ui.mixing_channel)).show_ui(ui,|ui| {
                    for channel in Channel::ALL {
                        let response=ui.selectable_value(&mut self.asset_ui.mixing_channel,channel,channel_label(channel));
                        self.workspace.regions.insert(format!("asset-mixing-channel-{}",channel.key()),response.rect);
                    }
                });
            self.workspace.regions.insert("asset-mixing-channel".into(),combo.response.rect);
            let channel=self.asset_ui.mixing_channel;
            let mut mixing=layer.channel_mixing.clone();
            let mut enabled=mixing.contains_key(&channel);
            let response=ui.checkbox(&mut enabled,"Override this channel");
            self.workspace.regions.insert("asset-mixing-enabled".into(),response.rect);
            if enabled {
                let settings=mixing.entry(channel).or_default();
                let response=ui.add(egui::Slider::new(&mut settings.opacity,0. ..=1.).text("Channel opacity"));
                self.workspace.regions.insert("asset-mixing-opacity".into(),response.rect);
                ui.small("Multiplies the layer opacity.");
                if channel==Channel::Normal {
                    let combo=egui::ComboBox::from_id_salt("asset-mixing-normal")
                        .selected_text(settings.normal_blend.label()).show_ui(ui,|ui| {
                            for mode in NormalBlend::ALL {
                                let response=ui.selectable_value(&mut settings.normal_blend,mode,mode.label());
                                self.workspace.regions.insert(format!("asset-mixing-normal-{}",mode as u8),response.rect);
                            }
                        });
                    self.workspace.regions.insert("asset-mixing-normal".into(),combo.response.rect);
                    ui.small("Combine tangent-space normals before opacity. Replace uses the incoming direction.");
                } else {
                    let combo=egui::ComboBox::from_id_salt("asset-mixing-blend")
                        .selected_text(settings.blend.map_or("Inherit layer blend",BlendMode::label)).show_ui(ui,|ui| {
                            let response=ui.selectable_value(&mut settings.blend,None,"Inherit layer blend");
                            self.workspace.regions.insert("asset-mixing-blend-inherit".into(),response.rect);
                            for mode in BlendMode::ALL {
                                let response=ui.selectable_value(&mut settings.blend,Some(mode),mode.label());
                                self.workspace.regions.insert(format!("asset-mixing-blend-{}",mode as u8),response.rect);
                            }
                        });
                    self.workspace.regions.insert("asset-mixing-blend".into(),combo.response.rect);
                    if channel==Channel::Height {
                        ui.small("Height remains in metres. Minimum/Maximum choose the lower/higher relief.");
                    }
                }
            } else {
                mixing.remove(&channel);
                ui.small("Uses the layer opacity and blend. Normal defaults to Reoriented.");
            }
            let response=ui.button("Reset all channel overrides");
            self.workspace.regions.insert("asset-mixing-reset".into(),response.rect);
            if response.clicked() {mixing.clear();}
            if mixing!=layer.channel_mixing {changed=Some(mixing);}
        });
        self.workspace
            .regions
            .insert("asset-channel-mixing".into(), header.header_response.rect);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drawing_expanded_mixing_never_authors_or_resets_precise_values() {
        let mut app = Workbench::demo().unwrap();
        let mut layer = MaterialLayer::new(2, "Mixing", MaterialOperation::Fill);
        layer.channel_mixing.insert(
            Channel::BaseColor,
            ChannelMixing {
                opacity: 0.314159,
                blend: Some(BlendMode::Multiply),
                ..Default::default()
            },
        );
        let before = app.session.document.clone();
        let counts = app.session.history.counts();
        let ctx = egui::Context::default();
        for frame in 0..4 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 800.),
                )),
                ..Default::default()
            };
            if frame == 1 {
                let pos = app.workspace.regions["asset-channel-mixing"].center();
                input.events = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ];
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(app.asset_channel_mixing(ui, &layer).is_none())
                });
            });
            assert_eq!(app.session.document, before);
            assert_eq!(app.session.history.counts(), counts);
        }
        assert!(app.workspace.regions.contains_key("asset-mixing-opacity"));
        assert_eq!(layer.channel_mixing[&Channel::BaseColor].opacity, 0.314159);
    }
}
