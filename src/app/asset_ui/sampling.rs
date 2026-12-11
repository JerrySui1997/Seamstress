use super::*;
pub(super) fn intent(
    tool: &crate::session::brush_tools::BrushToolSnapshot,
    mode: PaintMode,
) -> Option<crate::asset::sampling::StrokeSampling> {
    mode.samples_material()
        .then(|| crate::asset::sampling::StrokeSampling {
            settings: tool.sampling.clone(),
            capture: None,
            knots: Vec::new(),
        })
}
impl Workbench {
    pub(super) fn brush_sampling_controls(&mut self, ui: &mut egui::Ui, set: u64, layer: u64) {
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        if !self.asset_ui.mode.samples_material() {
            return;
        }
        ui.small(if self.asset_ui.mode == PaintMode::CloneBelow {
            "Samples the visible material below this layer. Each gesture retains its source for replay."
        } else {
            "Samples visible material including earlier marks on this Paint layer. Each gesture retains its source for replay."
        });
        if self.asset_ui.mode == PaintMode::Smudge && self.asset_ui.polygon_tool {
            ui.colored_label(
                Color32::YELLOW,
                "Choose Brush above to smudge along a path.",
            );
        }
        let mut settings = tool.sampling.clone();
        if self.asset_ui.mode == PaintMode::Blur {
            let radius = ui.add(
                egui::Slider::new(&mut settings.blur_radius_texels, 0.25..=64.)
                    .text("Blur radius (reference px)"),
            );
            self.workspace
                .regions
                .insert("asset-sampling-blur-radius".into(), radius.rect);
        }
        if self.asset_ui.mode == PaintMode::Smudge {
            let pull =
                ui.add(egui::Slider::new(&mut settings.smudge_pull, 0. ..=1.).text("Smudge pull"));
            self.workspace
                .regions
                .insert("asset-sampling-smudge-pull".into(), pull.rect);
        }
        if self.asset_ui.paint_mask {
            ui.colored_label(
                Color32::YELLOW,
                "Turn Paint selected layer mask Off, or choose Paint/Erase/Clone to edit masks.",
            );
        }
        if settings != tool.sampling {
            self.cancel_drawing_for_brush_change();
            if let Err(error) =
                self.session
                    .update_brush_sampling(tool.binding, tool.tool_generation, settings)
            {
                self.workspace.notice = error;
            }
        }
    }
}
