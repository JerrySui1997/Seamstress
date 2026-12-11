//! Native adapter renders the shared scene with private depth, then composites in egui.
use crate::{
    asset::render::{MeshRenderer, ViewSettings},
    gpu::wgpu,
};
use eframe::{egui, egui_wgpu};
use std::sync::{Arc, Mutex};
struct Callback {
    renderer: Arc<Mutex<MeshRenderer>>,
    settings: ViewSettings,
    rect: egui::Rect,
    ctx: egui::Context,
}
impl egui_wgpu::CallbackTrait for Callback {
    fn prepare(
        &self,
        _: &wgpu::Device,
        _: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        _: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Ok(mut r) = self.renderer.lock() {
            let size = [
                (self.rect.width() * screen.pixels_per_point)
                    .round()
                    .max(1.) as u32,
                (self.rect.height() * screen.pixels_per_point)
                    .round()
                    .max(1.) as u32,
            ];
            if !matches!(r.prepare_native(size, &self.settings, encoder), Ok(true)) {
                self.ctx
                    .request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
        Vec::new()
    }
    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &egui_wgpu::CallbackResources,
    ) {
        if let Ok(r) = self.renderer.lock() {
            r.draw_native(pass)
        }
    }
}
pub fn canvas(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    renderer: Arc<Mutex<MeshRenderer>>,
    settings: ViewSettings,
) -> Result<(), String> {
    settings.validate()?;
    let error = renderer
        .lock()
        .map_err(|_| "Mesh renderer lock was poisoned")?
        .last_error
        .clone();
    ui.painter()
        .rect_filled(rect, 0., egui::Color32::from_rgb(20, 24, 29));
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Callback {
            renderer,
            settings,
            rect,
            ctx: ui.ctx().clone(),
        },
    ));
    if let Some(error) = error {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &error,
            egui::FontId::proportional(14.),
            egui::Color32::LIGHT_RED,
        );
        return Err(error);
    }
    Ok(())
}
