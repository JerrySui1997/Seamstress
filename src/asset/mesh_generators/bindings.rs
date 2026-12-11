//! Ordinary authored inputs are strict; only preset transport may defer roles.
use super::{Generator, RequiredInputs};
use crate::asset::{
    AssetProject,
    mesh_maps::{self, MeshMapKind},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputContext {
    Authored,
    PresetTemplate,
}

impl RequiredInputs {
    pub(crate) fn kinds(self) -> impl Iterator<Item = MeshMapKind> {
        [
            (self.ao, MeshMapKind::Ao),
            (self.curvature, MeshMapKind::Curvature),
            (self.object_normal, MeshMapKind::ObjectNormal),
            (self.position, MeshMapKind::Position),
        ]
        .into_iter()
        .filter_map(|(required, kind)| required.then_some(kind))
    }
}

pub(crate) fn validate_source_inputs(
    project: &AssetProject,
    set: u64,
    generator: &Generator,
    context: InputContext,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    generator.validate()?;
    project.texture_set(set)?;
    if context == InputContext::PresetTemplate {
        return Ok(());
    }
    for kind in generator.required_inputs().kinds() {
        if cancel() {
            return Err("Mesh generator validation cancelled".into());
        }
        mesh_maps::resolve_cancellable(project, set, kind, cancel)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_inactive_generator_requires_v9_without_mesh_map_providers() {
        use crate::asset::{
            MaterialLayer, MaterialOperation,
            effects::{EffectOperation, LayerEffect, MaskCombine, MaskSource},
        };
        let mut project = AssetProject::new(
            crate::asset::mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "version",
            )
            .unwrap(),
            [4, 4],
        )
        .unwrap();
        assert_eq!(crate::asset::archive::project_version(&project), 4);
        let generator =
            serde_json::from_value(serde_json::json!({"kind":"cavity_dirt","ao_weight":0}))
                .unwrap();
        let mut layer = MaterialLayer::new(2, "Inactive generator", MaterialOperation::Fill);
        let mut effect = LayerEffect::new(
            3,
            EffectOperation::Combine {
                source: MaskSource::MeshGenerator { generator },
                mode: MaskCombine::Multiply,
                inverted: false,
            },
        );
        effect.enabled = false;
        layer.mask.effects.push(effect);
        project.texture_sets[0].layers.push(layer);
        project.validate(4).unwrap();
        assert_eq!(crate::asset::archive::project_version(&project), 9);
        let mut document = crate::document::Document::default();
        document.set_asset(project).unwrap();
        assert_eq!(
            crate::asset::archive::decode(&crate::asset::archive::encode(&document).unwrap())
                .unwrap(),
            document
        );
    }
    #[test]
    fn template_context_only_defers_semantic_roles_and_authored_checks_active_terms_and_cancellation()
     {
        let project = AssetProject::new(
            crate::asset::mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "roles",
            )
            .unwrap(),
            [4, 4],
        )
        .unwrap();
        let generator = Generator::default();
        let error =
            validate_source_inputs(&project, 1, &generator, InputContext::Authored, &|| false)
                .unwrap_err();
        assert!(error.contains("Ambient occlusion"), "{error}");
        validate_source_inputs(
            &project,
            1,
            &generator,
            InputContext::PresetTemplate,
            &|| false,
        )
        .unwrap();
        assert!(
            validate_source_inputs(
                &project,
                99,
                &generator,
                InputContext::PresetTemplate,
                &|| false
            )
            .is_err()
        );
        assert!(
            validate_source_inputs(&project, 1, &generator, InputContext::Authored, &|| true)
                .unwrap_err()
                .contains("cancelled")
        );
        let inactive =
            serde_json::from_value(serde_json::json!({"kind":"cavity_dirt","ao_weight":0}))
                .unwrap();
        validate_source_inputs(&project, 1, &inactive, InputContext::Authored, &|| false).unwrap();
        let raw: crate::asset::effects::EffectOperation = serde_json::from_value(
            serde_json::json!({"type":"combine","source":{"type":"image","image":"0".repeat(64)}}),
        )
        .unwrap();
        assert!(
            raw.validate_sources_in_context(&project, 1, InputContext::PresetTemplate, &|| false)
                .is_err(),
            "raw resources remain strict in templates"
        );
    }
}
