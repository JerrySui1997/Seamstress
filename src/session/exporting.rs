//! Shared export configuration and compact non-mutating plan observation.
use super::EditorSession;
use crate::asset::{
    export::template::{self, OutputTemplate},
    export::{ExportOptions, ExportSelection},
};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn selection(params: &Value, root: &Path) -> Result<ExportSelection, String> {
    if params.get("template").is_some() && params.get("template_file").is_some() {
        return Err("Use either an inline export template or template_file".into());
    }
    let mut values = serde_json::Map::new();
    for key in [
        "texture_sets",
        "maps",
        "set_overrides",
        "template",
        "format",
        "jpeg_quality",
        "padding",
    ] {
        if let Some(value) = params.get(key) {
            values.insert(key.into(), value.clone());
        }
    }
    if let Some(file) = params.get("template_file") {
        let path = crate::bridge::resolve_path(
            root,
            file.as_str().ok_or("template_file must be a path")?,
            true,
        )?;
        values.insert(
            "template".into(),
            serde_json::to_value(template::read_template(&path)?).map_err(|e| e.to_string())?,
        );
    }
    serde_json::from_value(Value::Object(values)).map_err(|e| e.to_string())
}

impl EditorSession {
    pub(super) fn export_plan(&self, params: &Value, root: &Path) -> Result<Value, String> {
        self.check_revision(
            params["expected_revision"]
                .as_u64()
                .ok_or("Missing expected_revision")?,
        )?;
        let selection = selection(params, root)?;
        let resolution = params
            .get("resolution")
            .map(|v| serde_json::from_value(v.clone()).map_err(|e| e.to_string()))
            .transpose()?;
        let options = ExportOptions {
            resolution,
            preset: params["preset"].as_str().unwrap_or("unity_urp_lit"),
            bit_depth: params["bit_depth"].as_u64().unwrap_or(8) as u8,
            selection: &selection,
        };
        let project = self.document.asset.as_ref().ok_or("Import a mesh first")?;
        let plan = options.plan(project)?;
        let offset = params["offset"].as_u64().unwrap_or(0) as usize;
        let limit = params["limit"].as_u64().unwrap_or(8).clamp(1, 16) as usize;
        let summary = params["summary_only"].as_bool().unwrap_or(true);
        let sets=plan.iter().skip(offset).take(limit).map(|set| {
            let outputs=set.outputs.iter().map(|o|if summary {
                json!({"id":o.definition.id,"filename":o.filename,"format":o.format,"bit_depth":o.bit_depth,"binding":o.definition.binding,"semantic":o.definition.semantic})
            }else{serde_json::to_value(o).expect("planned outputs serialize")}).collect::<Vec<_>>();
            json!({"texture_set_id":set.set.id,"name":set.set.name,"resolution":set.resolution,
                "bit_depth":set.bit_depth,"container":set.container,"padding":set.padding,"outputs":outputs})
        }).collect::<Vec<_>>();
        let next = (offset.saturating_add(sets.len()) < plan.len())
            .then_some(offset.saturating_add(sets.len()));
        Ok(
            json!({"revision":self.revision,"preset":options.preset,"total_sets":plan.len(),"offset":offset,"next_offset":next,"sets":sets}),
        )
    }

    pub(super) fn export_template_get(&self, params: &Value, root: &Path) -> Result<Value, String> {
        if let Some(revision) = params.get("expected_revision") {
            self.check_revision(revision.as_u64().ok_or("Invalid expected_revision")?)?;
        }
        let path = crate::bridge::resolve_path(
            root,
            params["path"].as_str().ok_or("Missing template path")?,
            true,
        )?;
        Ok(json!({"revision":self.revision,"template":template::read_template(&path)?}))
    }

    pub(super) fn export_template_save(
        &self,
        params: &Value,
        root: &Path,
    ) -> Result<Value, String> {
        self.check_revision(
            params["expected_revision"]
                .as_u64()
                .ok_or("Missing expected_revision")?,
        )?;
        let path = crate::bridge::resolve_path(
            root,
            params["path"].as_str().ok_or("Missing template path")?,
            false,
        )?;
        let template: OutputTemplate =
            serde_json::from_value(params["template"].clone()).map_err(|e| e.to_string())?;
        template::save_template_new(&path, &template)?;
        Ok(json!({"revision":self.revision,"saved":path}))
    }
}
