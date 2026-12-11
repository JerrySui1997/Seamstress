use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceAsset {
    pub name: String,
    pub original_path: Option<String>,
    pub encoded_base64: String,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axes {
    X,
    Y,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Emphasis {
    Painted,
    Structured,
    Directional,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Operation {
    Diagnose {
        expected_columns: Option<u32>,
    },
    Crop {
        rect: [u32; 4],
    },
    Perspective {
        corners: [[f32; 2]; 4],
    },
    Grid {
        points: Vec<Vec<[f32; 2]>>,
    },
    Cuts {
        overlap: [Option<u32>; 2],
        axes: Axes,
        emphasis: Emphasis,
        feather: u32,
        #[serde(default)]
        mask: Option<Arc<SourceAsset>>,
    },
    PeriodicSmooth,
    Stochastic {
        seed: u64,
        scale: u32,
        sharpness: f32,
        restore_luminance: bool,
    },
    PythonEffect {
        plugin_id: String,
        parameters: serde_json::Value,
    },
    Reconstruction {
        #[serde(default)]
        settings: crate::reconstruction::ReconstructionSettings,
        #[serde(default)]
        state: Option<Arc<crate::reconstruction::ReconstructionBranch>>,
        #[serde(default)]
        sources: crate::preview::Material,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub operation: Operation,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Extensions {
    pub python_executable: Option<String>,
    pub search_path: Option<String>,
    pub enabled: Vec<String>,
    #[serde(default)]
    pub trusted_root: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Document {
    pub version: u32,
    pub name: String,
    pub source: Option<Arc<SourceAsset>>,
    /// Evaluation order is bottom to top; the last element is shown at the top.
    pub layers: Vec<Layer>,
    pub next_id: u64,
    #[serde(default)]
    pub extensions: Extensions,
    #[serde(default)]
    pub material: crate::preview::Material,
    /// Legacy/active-layer compatibility mirror. Reconstruction stack nodes are
    /// authoritative whenever present; changing this mirror is not an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconstruction: Option<Arc<crate::reconstruction::ReconstructionBranch>>,
    #[serde(default)]
    pub asset: Option<Arc<crate::asset::AssetProject>>,
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.asset == other.asset && self.same_non_asset_fields(other)
    }
}

impl Document {
    fn same_non_asset_fields(&self, other: &Self) -> bool {
        self.version == other.version
            && self.name == other.name
            && self.source == other.source
            && self.layers == other.layers
            && self.next_id == other.next_id
            && self.extensions == other.extensions
            && self.material == other.material
            && (self
                .layers
                .iter()
                .any(|layer| matches!(layer.operation, Operation::Reconstruction { .. }))
                || self.reconstruction == other.reconstruction)
    }
}

impl Serialize for Document {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let legacy = self.reconstruction_ids().is_empty() && self.reconstruction.is_some();
        let mut doc = serializer.serialize_struct(
            "Document",
            7 + usize::from(legacy) + usize::from(self.asset.is_some()),
        )?;
        doc.serialize_field("version", &self.version)?;
        doc.serialize_field("name", &self.name)?;
        doc.serialize_field("source", &self.source)?;
        doc.serialize_field("layers", &self.layers)?;
        doc.serialize_field("next_id", &self.next_id)?;
        doc.serialize_field("extensions", &self.extensions)?;
        doc.serialize_field("material", &self.material)?;
        if let Some(asset) = &self.asset {
            doc.serialize_field("asset", asset)?;
        }
        if legacy {
            doc.serialize_field("reconstruction", &self.reconstruction)?;
        }
        doc.end()
    }
}

impl Default for Document {
    fn default() -> Self {
        Self {
            version: 1,
            name: "Untitled material".into(),
            source: None,
            layers: vec![],
            next_id: 1,
            extensions: Extensions::default(),
            material: crate::preview::Material::default(),
            reconstruction: None,
            asset: None,
        }
    }
}

impl Document {
    pub fn set_asset(&mut self, asset: crate::asset::AssetProject) -> Result<(), String> {
        self.set_asset_in_context(asset, crate::asset::mesh_generators::InputContext::Authored)
    }
    pub(crate) fn set_asset_in_context(
        &mut self,
        asset: crate::asset::AssetProject,
        context: crate::asset::mesh_generators::InputContext,
    ) -> Result<(), String> {
        let next_id = asset
            .texture_sets
            .iter()
            .map(|s| s.id)
            .chain(
                asset
                    .texture_sets
                    .iter()
                    .flat_map(|set| set.layers.iter().map(|layer| layer.id)),
            )
            .chain(asset.selections.iter().map(|selection| selection.id))
            .chain(
                asset
                    .texture_sets
                    .iter()
                    .flat_map(|set| &set.layers)
                    .flat_map(|layer| layer.effects.iter().chain(&layer.mask.effects))
                    .map(|effect| effect.id),
            )
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Identity limit reached")?;
        asset.validate_with_work_in_context(
            next_id,
            &|| false,
            &Default::default(),
            &Default::default(),
            context,
        )?;
        *self = Self {
            version: 4,
            name: asset.mesh.name.clone(),
            next_id,
            asset: Some(Arc::new(asset)),
            ..Self::default()
        };
        Ok(())
    }
    pub fn add(&mut self, name: &str, operation: Operation) -> Result<u64, String> {
        if self.asset.is_some() {
            return Err("Choose a material effect in the asset texture-set stack".into());
        }
        self.can_add()?;
        if let Operation::Reconstruction {
            settings,
            state,
            sources,
        } = &operation
        {
            validate_reconstruction(settings, state.as_deref(), sources)?;
            self.version = 3;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.layers.push(Layer {
            id,
            name: name.into(),
            enabled: true,
            operation,
        });
        Ok(id)
    }
    fn can_add(&self) -> Result<(), String> {
        if self.layers.len() >= 128 || self.next_id == u64::MAX || self.next_id == 0 {
            return Err(
                "Stack limit reached: at most 128 layers and valid identities are required".into(),
            );
        }
        Ok(())
    }
    pub fn duplicate(&mut self, id: u64) -> Result<u64, String> {
        self.can_add()?;
        let index = self.index(id)?;
        let mut layer = self.layers[index].clone();
        if let Operation::Reconstruction { state, .. } = &mut layer.operation {
            *state = None;
        }
        layer.id = self.next_id;
        self.next_id += 1;
        layer.name.push_str(" copy");
        let new_id = layer.id;
        self.layers.insert(index + 1, layer);
        Ok(new_id)
    }
    pub fn move_layer(&mut self, id: u64, destination: usize) -> Result<(), String> {
        let index = self.index(id)?;
        if destination >= self.layers.len() {
            return Err("Layer destination is outside the stack".into());
        }
        let layer = self.layers.remove(index);
        self.layers.insert(destination, layer);
        Ok(())
    }
    pub fn remove(&mut self, id: u64) -> Result<(), String> {
        let index = self.index(id)?;
        let bound = self.alias_is_bound(id);
        self.layers.remove(index);
        if self.reconstruction_ids().is_empty() {
            self.reconstruction = None;
        } else if bound {
            self.sync_reconstruction_alias(self.default_reconstruction_id());
        }
        Ok(())
    }
    fn index(&self, id: u64) -> Result<usize, String> {
        self.layers
            .iter()
            .position(|l| l.id == id)
            .ok_or_else(|| format!("Unknown layer {id}"))
    }
    pub fn active(&self) -> impl Iterator<Item = &Layer> {
        self.layers.iter().filter(|layer| layer.enabled)
    }
    pub fn reconstruction_ids(&self) -> Vec<u64> {
        self.layers
            .iter()
            .filter_map(|layer| {
                matches!(layer.operation, Operation::Reconstruction { .. }).then_some(layer.id)
            })
            .collect()
    }
    pub fn reconstruction_state(
        &self,
        id: u64,
    ) -> Option<&Arc<crate::reconstruction::ReconstructionBranch>> {
        match &self.layers.iter().find(|layer| layer.id == id)?.operation {
            Operation::Reconstruction { state, .. } => state.as_ref(),
            _ => None,
        }
    }
    pub fn reconstruction_settings(
        &self,
        id: u64,
    ) -> Option<&crate::reconstruction::ReconstructionSettings> {
        match &self.layers.iter().find(|layer| layer.id == id)?.operation {
            Operation::Reconstruction { settings, .. } => Some(settings),
            _ => None,
        }
    }
    pub fn reconstruction_sources(&self, id: u64) -> Option<&crate::preview::Material> {
        match &self.layers.iter().find(|layer| layer.id == id)?.operation {
            Operation::Reconstruction { sources, .. } => Some(sources),
            _ => None,
        }
    }
    fn alias_is_bound(&self, id: u64) -> bool {
        self.reconstruction
            .as_ref()
            .zip(self.reconstruction_state(id))
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }
    fn default_reconstruction_id(&self) -> Option<u64> {
        self.layers
            .iter()
            .rev()
            .find(|layer| {
                layer.enabled && matches!(layer.operation, Operation::Reconstruction { .. })
            })
            .or_else(|| {
                self.layers
                    .iter()
                    .rev()
                    .find(|layer| matches!(layer.operation, Operation::Reconstruction { .. }))
            })
            .map(|layer| layer.id)
    }
    pub fn sync_reconstruction_alias(&mut self, id: Option<u64>) {
        self.reconstruction = id.and_then(|id| self.reconstruction_state(id).cloned());
    }
    pub fn set_reconstruction_state(
        &mut self,
        id: u64,
        next: Option<Arc<crate::reconstruction::ReconstructionBranch>>,
    ) -> Result<(), String> {
        self.replace_reconstruction_state(id, next, true)
    }
    // Worker results already passed graph/cache validation off the UI thread.
    pub(crate) fn accept_reconstruction_state(
        &mut self,
        id: u64,
        next: Arc<crate::reconstruction::ReconstructionBranch>,
    ) -> Result<(), String> {
        self.replace_reconstruction_state(id, Some(next), false)
    }
    fn replace_reconstruction_state(
        &mut self,
        id: u64,
        next: Option<Arc<crate::reconstruction::ReconstructionBranch>>,
        validate: bool,
    ) -> Result<(), String> {
        let index = self.index(id)?;
        let bound = self.alias_is_bound(id);
        match &mut self.layers[index].operation {
            Operation::Reconstruction {
                settings,
                state,
                sources,
            } => {
                if let Some(branch) = &next {
                    if validate {
                        validate_reconstruction(&branch.settings, Some(branch), sources)?;
                    }
                    *settings = branch.settings.clone();
                }
                *state = next;
            }
            _ => return Err(format!("Layer {id} is not Reconstruction")),
        }
        if bound {
            self.sync_reconstruction_alias(Some(id));
        }
        Ok(())
    }
    pub fn set_reconstruction_settings(
        &mut self,
        id: u64,
        next: crate::reconstruction::ReconstructionSettings,
    ) -> Result<(), String> {
        crate::reconstruction::validate_settings(&next)?;
        let index = self.index(id)?;
        let bound = self.alias_is_bound(id);
        match &mut self.layers[index].operation {
            Operation::Reconstruction {
                settings, state, ..
            } => {
                if *settings != next {
                    if let Some(branch) = state {
                        let branch = Arc::make_mut(branch);
                        branch.settings = next.clone();
                        branch.bundle = None;
                    }
                    *settings = next;
                }
            }
            _ => return Err(format!("Layer {id} is not Reconstruction")),
        }
        if bound {
            self.sync_reconstruction_alias(Some(id));
        }
        Ok(())
    }
    pub fn set_reconstruction_sources(
        &mut self,
        id: u64,
        next: crate::preview::Material,
    ) -> Result<(), String> {
        validate_reconstruction_sources(&next)?;
        let index = self.index(id)?;
        let bound = self.alias_is_bound(id);
        match &mut self.layers[index].operation {
            Operation::Reconstruction { sources, state, .. } => {
                if *sources != next {
                    if let Some(branch) = state {
                        Arc::make_mut(branch).bundle = None;
                    }
                    *sources = next;
                }
            }
            _ => return Err(format!("Layer {id} is not Reconstruction")),
        }
        if bound {
            self.sync_reconstruction_alias(Some(id));
        }
        Ok(())
    }
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut doc: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if doc.asset.is_some() {
            return Err("Open asset projects from their portable .twproj archive".into());
        }
        doc.validate()?;
        doc.migrate_legacy_reconstruction()?;
        Ok(doc)
    }
    pub(crate) fn same_authored_cancellable(
        &self,
        other: &Self,
        cancel: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        match (&self.asset, &other.asset) {
            (Some(a), Some(b)) if !Arc::ptr_eq(a, b) => {
                if !crate::asset::evaluator::incremental::same_authored_project(a, b, cancel)? {
                    return Ok(false);
                }
            }
            (None, None) | (Some(_), Some(_)) => {}
            _ => return Ok(false),
        }
        Ok(self.same_non_asset_fields(other))
    }
    pub fn validate(&self) -> Result<(), String> {
        self.validate_cancellable(&|| false)
    }
    pub(crate) fn validate_cancellable(&self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        self.validate_with_work(
            cancel,
            &crate::asset::stabilization::control::Counters::default(),
            &Default::default(),
        )
    }
    pub(crate) fn validate_with_work(
        &self,
        cancel: &dyn Fn() -> bool,
        counters: &crate::asset::stabilization::control::Counters,
        scratch: &crate::asset::stabilization::control::ScratchBudget,
    ) -> Result<(), String> {
        self.validate_with_work_in_context(
            cancel,
            counters,
            scratch,
            crate::asset::mesh_generators::InputContext::Authored,
        )
    }
    pub(crate) fn validate_with_work_in_context(
        &self,
        cancel: &dyn Fn() -> bool,
        counters: &crate::asset::stabilization::control::Counters,
        scratch: &crate::asset::stabilization::control::ScratchBudget,
        context: crate::asset::mesh_generators::InputContext,
    ) -> Result<(), String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        let doc = self;
        if !matches!(doc.version, 1..=4) {
            return Err(format!("Unsupported project version {}", doc.version));
        }
        let mut ids = crate::asset::stabilization::control::ScratchSet::new(Some(scratch))?;
        for layer in &doc.layers {
            if layer.id == 0 || !ids.insert(layer.id)? || layer.id >= doc.next_id {
                return Err("Invalid or duplicate layer identity".into());
            }
        }
        if doc.next_id == 0 || doc.next_id == u64::MAX {
            return Err("Invalid next layer identity".into());
        }
        if let Some(asset) = &doc.asset {
            if doc.version != 4
                || doc.source.is_some()
                || !doc.layers.is_empty()
                || doc.reconstruction.is_some()
                || !doc.material.maps.is_empty()
            {
                return Err(
                    "Asset projects require version 4 and their own texture-set stacks".into(),
                );
            }
            asset.validate_with_work_in_context(doc.next_id, cancel, counters, scratch, context)?;
        }
        if doc.layers.len() > 128 {
            return Err("Projects support at most 128 layers".into());
        }
        for layer in &doc.layers {
            if let Operation::Reconstruction {
                settings,
                state,
                sources,
            } = &layer.operation
            {
                validate_reconstruction(settings, state.as_deref(), sources)?;
            }
        }
        Ok(())
    }
    fn migrate_legacy_reconstruction(&mut self) -> Result<(), String> {
        let doc = self;
        if doc.reconstruction_ids().is_empty() {
            if let Some(branch) = doc.reconstruction.clone() {
                let enabled = branch.enabled;
                let mut sources = crate::preview::Material::default();
                if branch.settings.imported_geometry {
                    sources.maps = doc
                        .material
                        .maps
                        .iter()
                        .filter(|(slot, _)| {
                            matches!(
                                slot,
                                crate::preview::MapSlot::Height | crate::preview::MapSlot::Normal
                            )
                        })
                        .map(|(slot, asset)| (*slot, asset.clone()))
                        .collect();
                }
                doc.add(
                    "Reconstruction",
                    Operation::Reconstruction {
                        settings: branch.settings.clone(),
                        state: Some(branch),
                        sources,
                    },
                )?;
                doc.layers.last_mut().unwrap().enabled = enabled;
            }
        }
        if !doc.reconstruction_ids().is_empty() {
            doc.version = 3;
            doc.sync_reconstruction_alias(doc.default_reconstruction_id());
        }
        Ok(())
    }
}

fn validate_reconstruction_sources(sources: &crate::preview::Material) -> Result<(), String> {
    if sources.maps.keys().any(|slot| {
        !matches!(
            slot,
            crate::preview::MapSlot::Height | crate::preview::MapSlot::Normal
        )
    }) {
        return Err("Reconstruction sources support only height and normal maps".into());
    }
    Ok(())
}

fn validate_reconstruction(
    settings: &crate::reconstruction::ReconstructionSettings,
    state: Option<&crate::reconstruction::ReconstructionBranch>,
    sources: &crate::preview::Material,
) -> Result<(), String> {
    crate::reconstruction::validate_settings(settings)?;
    validate_reconstruction_sources(sources)?;
    if let Some(branch) = state {
        crate::reconstruction::graph::validate(&branch.graph)?;
        crate::reconstruction::validate_settings(&branch.settings)?;
        if settings != &branch.settings {
            return Err("Reconstruction layer settings do not match its state".into());
        }
        if branch.input_hash.len() != 64
            || !branch.input_hash.bytes().all(|b| b.is_ascii_hexdigit())
            || branch.graph.width == 0
            || branch.graph.height == 0
        {
            return Err("Invalid reconstruction input binding".into());
        }
        if let Some(bundle) = &branch.bundle
            && bundle.settings_hash != crate::reconstruction::settings_hash(branch)
        {
            return Err("Stored reconstruction does not match its authored settings".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod preparation_metadata_tests {
    use super::*;
    #[test]
    fn prepared_equal_metadata_comparison_borrows_large_strings() {
        let first = Document {
            name: "n".repeat(1024 * 1024),
            extensions: Extensions {
                search_path: Some("p".repeat(1024 * 1024)),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut second = first.clone();
        let (equal, bytes) = crate::allocation_probe::allocated(|| {
            first.same_authored_cancellable(&second, &|| false)
        });
        assert!(equal.unwrap());
        assert_eq!(
            bytes, 0,
            "Borrowed comparison must allocate no metadata copies"
        );
        second.extensions.enabled.push("different".into());
        assert!(!first.same_authored_cancellable(&second, &|| false).unwrap());
        assert!(first.same_authored_cancellable(&second, &|| true).is_err());
    }
}
