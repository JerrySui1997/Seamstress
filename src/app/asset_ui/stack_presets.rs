use super::*;
use crate::asset::stack_presets::Kind;

pub(super) struct StackPresetUi {
    pub kind: Kind,
    pub name: String,
    pub query: String,
    pub items: Vec<Value>,
    pub selected: Option<Value>,
}
impl Default for StackPresetUi {
    fn default() -> Self {
        Self {
            kind: Kind::Material,
            name: String::new(),
            query: String::new(),
            items: Vec::new(),
            selected: None,
        }
    }
}
impl Workbench {
    pub(super) fn asset_stack_preset_controls(&mut self, ui: &mut egui::Ui, set: u64, layer: u64) {
        let header=egui::CollapsingHeader::new("Reusable material and mask").id_salt("asset-stack-presets").show(ui,|ui| {
            let busy=self.asset_ui.preset_pending.is_some() || self.asset_ui.pending_command.is_some();
            ui.add_enabled_ui(!busy,|ui| {
                let before=self.asset_ui.stack_presets.kind;
                ui.horizontal(|ui| {
                    for (kind,label,key) in [(Kind::Material,"Material stack","material"),(Kind::Mask,"Mask stack","mask")] {
                        let response=ui.selectable_value(&mut self.asset_ui.stack_presets.kind,kind,label);
                        self.workspace.regions.insert(format!("asset-stack-kind-{key}"),response.rect);
                    }
                });
                if before!=self.asset_ui.stack_presets.kind {self.asset_ui.stack_presets.items.clear();self.asset_ui.stack_presets.selected=None;}
                ui.label("Preset name");
                let response=ui.text_edit_singleline(&mut self.asset_ui.stack_presets.name);
                self.workspace.regions.insert("asset-stack-name".into(),response.rect);
                let response=ui.add_enabled(!self.asset_ui.stack_presets.name.trim().is_empty(),egui::Button::new("Save selected stack"));
                self.workspace.regions.insert("asset-stack-save".into(),response.rect);
                if response.clicked() {
                    self.request_brush_preset("asset.preset.save",json!({"expected_revision":self.session.revision,"texture_set_id":set,"layer_id":layer,"kind":self.asset_ui.stack_presets.kind,"name":self.asset_ui.stack_presets.name}));
                }
                ui.small(match self.asset_ui.stack_presets.kind {Kind::Material=>"Saves this layer and its children, including effects and embedded images.",Kind::Mask=>"Saves this layer's complete mask and ordered effects."});
                let response=ui.text_edit_singleline(&mut self.asset_ui.stack_presets.query);
                self.workspace.regions.insert("asset-stack-query".into(),response.rect);
                let response=ui.button("Find presets");
                self.workspace.regions.insert("asset-stack-search".into(),response.rect);
                if response.clicked() {
                    self.request_brush_preset("asset.preset.list",json!({"kind":self.asset_ui.stack_presets.kind,"query":self.asset_ui.stack_presets.query,"limit":100}));
                }
                let items=self.asset_ui.stack_presets.items.clone();
                for (index,item) in items.iter().enumerate() {
                    let response=ui.selectable_label(self.asset_ui.stack_presets.selected.as_ref().is_some_and(|s|s["id"]==item["id"]),item["name"].as_str().unwrap_or("Preset"));
                    self.workspace.regions.insert(format!("asset-stack-item-{index}"),response.rect);
                    if response.clicked() {self.request_brush_preset("asset.preset.get",json!({"id":item["id"]}));}
                }
                if let Some(preset)=self.asset_ui.stack_presets.selected.clone() {
                    ui.label(preset["name"].as_str().unwrap_or("Preset"));
                    if preset["required_mesh"].is_string() {ui.small("Contains mesh-bound painting or selections; requires the matching source mesh.");}
                    let is_mask=preset["kind"]=="mask";
                    let response=ui.button(if is_mask {"Replace selected mask"} else {"Add material stack"});
                    self.workspace.regions.insert("asset-stack-apply".into(),response.rect);
                    if response.clicked() {
                        self.asset_command("asset.preset.apply",json!({"expected_revision":self.session.revision,"texture_set_id":set,"layer_id":layer,"id":preset["id"],"preset_sha256":preset["preset_sha256"]}));
                    }
                    ui.small("Apply creates one undo step. Saved packs remain independent of later edits.");
                }
            });
            if busy {ui.label("Preparing preset…");}
        });
        self.workspace
            .regions
            .insert("asset-stack-presets".into(), header.header_response.rect);
    }
}
