use super::Workbench;
use crate::{
    pixels::{MapKind, Pixels},
    presets::Workflow,
    recipe,
};
use eframe::egui;
use std::path::PathBuf;

impl Workbench {
    pub fn start_image_export(&mut self, path: PathBuf, gutter: usize) -> Result<u64, String> {
        if !self.render_ready() {
            return Err("Wait for the current stack to finish before exporting".into());
        }
        if path.exists() {
            return Err("Choose a new output filename".into());
        }
        let evaluation = self.evaluation.as_ref().unwrap();
        if !evaluation.reconstruction_issues.is_empty() {
            return Err("Reconstruction is stale or unfinished; analyze or bypass the affected layer before exporting".into());
        }
        let output = evaluation.output.clone();
        let remembered = path.clone();
        let id = self.session.jobs.submit(
            self.session.revision,
            path.to_string_lossy().into(),
            move || {
                Self::write_new(
                    &path,
                    &if gutter > 0 {
                        output.wrap_gutter(gutter)?.png()?
                    } else {
                        output.png()?
                    },
                )
            },
        )?;
        self.last_job = Some(id);
        self.remember_export(&remembered);
        self.workspace.notice.clear();
        Ok(id)
    }
    pub fn start_recipe_export(&mut self, path: PathBuf) -> Result<u64, String> {
        if !self.render_ready() {
            return Err("Wait for the current stack to finish".into());
        }
        if path.exists() {
            return Err("Choose a new output filename".into());
        }
        let doc = self.session.document.clone();
        let remembered = path.clone();
        let id = self.session.jobs.submit(
            self.session.revision,
            path.to_string_lossy().into(),
            move || {
                let recipe = recipe::compile(&doc)?;
                Self::write_new(
                    &path,
                    &serde_json::to_vec_pretty(&recipe).map_err(|e| e.to_string())?,
                )
            },
        )?;
        self.last_job = Some(id);
        self.remember_export(&remembered);
        self.workspace.notice.clear();
        Ok(id)
    }
    pub fn start_companion_export(
        &mut self,
        input: PathBuf,
        output: PathBuf,
        kind: MapKind,
        gutter: usize,
    ) -> Result<u64, String> {
        if !self.render_ready() {
            return Err("Wait for the current stack to finish".into());
        }
        if output.exists() {
            return Err("Choose a new output filename".into());
        }
        let doc = self.session.document.clone();
        let remembered = output.clone();
        let id = self.session.jobs.submit(
            self.session.revision,
            output.to_string_lossy().into(),
            move || {
                let recipe = recipe::compile(&doc)?;
                let map = Pixels::decode(&std::fs::read(input).map_err(|e| e.to_string())?)?;
                let result = recipe::replay(&map, &recipe, kind)?;
                Self::write_new(
                    &output,
                    &if gutter > 0 {
                        result.wrap_gutter(gutter)?.png()?
                    } else {
                        result.png()?
                    },
                )
            },
        )?;
        self.last_job = Some(id);
        self.remember_export(&remembered);
        self.workspace.notice.clear();
        Ok(id)
    }
    pub(super) fn transfers_window(&mut self, context: &egui::Context) {
        if !self.show_transfers {
            return;
        }
        let mut open = true;
        egui::Window::new("Export and workflow files").open(&mut open).default_width(570.).resizable(true).show(context,|ui|{
            ui.heading("Texture export");
            if let Some(e)=&self.evaluation {
                ui.label(format!("Final tile: {} × {} pixels · PNG",e.output.width,e.output.height));
                ui.small(format!("With padding: {} × {} pixels",e.output.width+self.gutter*2,e.output.height+self.gutter*2));
            }
            ui.add(egui::Slider::new(&mut self.gutter,0..=64).text("Wrap padding (pixels)"));
            ui.small("Padding repeats pixels outside the tile. Use the tile interior for repeating UVs.");
            if ui.add_enabled(self.render_ready(),egui::Button::new("Export final texture…")).clicked()
                && let Some(path)=self.default_export_dialog().add_filter("PNG",&["png"]).set_file_name("texture.png").save_file(){let result=self.start_image_export(path,self.gutter).map(|_|());self.ui_result(result);}
            ui.separator();
            ui.collapsing("Companion maps — reuse the same alignment and cuts",|ui|{
                ui.label("Choose a map matching the original source dimensions. The resolved transforms and seam paths are replayed onto it.");
                egui::ComboBox::from_label("Map type").selected_text(map_label(self.companion_kind)).show_ui(ui,|ui|{for kind in [MapKind::Data,MapKind::Normal,MapKind::Colour]{ui.selectable_value(&mut self.companion_kind,kind,map_label(kind));}});
                ui.small("Colour-only stages cannot be replayed onto normal or data maps. Normals use OpenGL +Y.");
                if ui.button("Choose companion map and export…").clicked() && let Some(input)=rfd::FileDialog::new().add_filter("Companion map",&["png","tif","tiff"]).pick_file() && let Some(output)=self.default_export_dialog().set_file_name("companion-output.png").save_file(){let result=self.start_companion_export(input,output,self.companion_kind,self.gutter).map(|_|());self.ui_result(result);}
                if ui.button("Save resolved replay recipe…").clicked() && let Some(path)=self.default_export_dialog().set_file_name("texture-recipe.json").save_file(){let result=self.start_recipe_export(path).map(|_|());self.ui_result(result);}
            });
            ui.collapsing("Reusable workflows",|ui|{
                ui.small("A workflow stores effect settings without source pixels or extension trust. Verify pixel-based guides when using a different source.");
                if ui.button("Save current workflow…").clicked() && let Some(path)=self.default_export_dialog().set_file_name("workflow.json").save_file(){let workflow=Workflow::capture(&self.session.document);let result=serde_json::to_vec_pretty(&workflow).map_err(|e|e.to_string()).and_then(|bytes|Self::write_new(&path,&bytes));self.ui_result(result);}
                if ui.button("Load workflow and replace layers…").clicked() && let Some(path)=rfd::FileDialog::new().pick_file(){let result=std::fs::read_to_string(path).map_err(|e|e.to_string()).and_then(|text|Workflow::parse(&text));match result{Ok(workflow)=>{let previous=self.session.document.clone();match workflow.apply_to(&mut self.session.document){Ok(())=>{self.selected=self.session.document.layers.last().map(|l|l.id);self.parameter_layer=None;self.changed(previous);},Err(e)=>self.workspace.notice=e}},Err(e)=>self.workspace.notice=e}}
            });
            if let Some(id)=self.last_job&&let Ok(status)=self.session.jobs.status(id){ui.separator();match status.state.as_str(){"complete"=>{ui.colored_label(egui::Color32::from_rgb(128,212,199),"Export complete");},"error"=>{ui.colored_label(egui::Color32::LIGHT_RED,status.error.unwrap_or_default());},_=>{ui.spinner();ui.label("Exporting…");}}ui.label(status.path);}
        });
        self.show_transfers = open;
    }
}
fn map_label(kind: MapKind) -> &'static str {
    match kind {
        MapKind::Data => "Greyscale / data (linear)",
        MapKind::Normal => "Normal (OpenGL +Y)",
        MapKind::Colour => "Base colour (sRGB)",
    }
}
