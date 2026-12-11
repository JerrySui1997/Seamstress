//! Immutable per-stroke paint protection, separate from persistent layer masks.
use super::AssetProject;
use serde::{Deserialize, Serialize};

fn require_mask_image(project: &AssetProject, key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 64 {
        return Err("Mask image keys must contain 1–64 bytes".into());
    }
    project.require_resource(key)?;
    if project.resources[key].bytes.starts_with(b"TWSAMP01") {
        return Err("Material sampling captures are not bitmap masks; import a mask image or clear the binding".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QuickMaskSettings {
    pub enabled: bool,
    pub selection: Option<u64>,
    pub image: Option<String>,
    pub inverted: bool,
    pub excluded_selection: Option<u64>,
    pub excluded_parts: Vec<u32>,
}
impl QuickMaskSettings {
    pub fn is_active(&self) -> bool {
        self.enabled || self.excluded_selection.is_some() || !self.excluded_parts.is_empty()
    }
    pub fn heap_bytes(&self) -> usize {
        self.excluded_parts
            .capacity()
            .saturating_mul(4)
            .saturating_add(self.image.as_ref().map_or(0, String::capacity))
    }
    pub fn capture_bytes(&self, project: &AssetProject) -> usize {
        let faces = |id: Option<u64>| {
            id.and_then(|id| project.selections.iter().find(|s| s.id == id))
                .map_or(0, |s| s.triangles.len())
        };
        let selected = if self.enabled {
            faces(self.selection)
        } else {
            0
        };
        selected
            .saturating_add(faces(self.excluded_selection))
            .saturating_mul(4)
            .saturating_add(self.heap_bytes())
            .saturating_add(1024)
    }
    pub fn validate(&self, project: &AssetProject) -> Result<(), String> {
        if self
            .image
            .as_ref()
            .is_some_and(|key| key.is_empty() || key.len() > 64)
        {
            return Err("Mask image keys must contain 1–64 bytes".into());
        }
        if self.selection == Some(0) || self.excluded_selection == Some(0) {
            return Err("Paint protection selection IDs must be positive, or null to clear".into());
        }
        if self.excluded_parts.len() > 4096
            || self.excluded_parts.windows(2).any(|v| v[0] >= v[1])
            || self
                .excluded_parts
                .iter()
                .any(|&id| id as usize >= project.mesh.parts.len())
        {
            return Err(
                "Excluded parts must be sorted, unique and inside the current mesh (maximum 4096)"
                    .into(),
            );
        }
        if let Some(id) = self.excluded_selection
            && !project
                .selections
                .iter()
                .any(|s| s.id == id && s.mesh_hash == project.mesh.sha256)
        {
            return Err(
                "Excluded selection unavailable; choose another selection or restore geometry"
                    .into(),
            );
        }
        if !self.enabled {
            return Ok(());
        }
        if let Some(id) = self.selection {
            let selected = project.selections.iter().find(|s| s.id == id).ok_or(
                "Quick mask selection unavailable; choose another selection or Clear quick mask",
            )?;
            if selected.mesh_hash != project.mesh.sha256 {
                return Err("Quick mask selection is bound to another mesh".into());
            }
        }
        if let Some(image) = &self.image {
            require_mask_image(project, image)?;
        }
        Ok(())
    }
    pub fn capture(&self, project: &AssetProject) -> Result<Option<StrokeProtection>, String> {
        self.capture_cancellable(project, &|| false)
    }
    pub fn capture_cancellable(
        &self,
        project: &AssetProject,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<StrokeProtection>, String> {
        self.validate(project)?;
        if !self.is_active() {
            return Ok(None);
        }
        let capture = |id| -> Result<Vec<u32>, String> {
            let source = &project
                .selections
                .iter()
                .find(|s| s.id == id)
                .unwrap()
                .triangles;
            let mut faces = Vec::new();
            faces
                .try_reserve_exact(source.len())
                .map_err(|_| "Quick mask allocation failed")?;
            for chunk in source.chunks(4096) {
                if cancel() {
                    return Err("Quick mask capture cancelled".into());
                }
                faces.extend_from_slice(chunk);
            }
            faces.sort_unstable();
            faces.dedup();
            if cancel() {
                return Err("Quick mask capture cancelled".into());
            }
            Ok(faces)
        };
        let triangles = if self.enabled {
            self.selection.map(capture).transpose()?
        } else {
            None
        };
        let excluded_faces = self
            .excluded_selection
            .map(capture)
            .transpose()?
            .unwrap_or_default();
        Ok(Some(StrokeProtection {
            mesh_hash: project.mesh.sha256.clone(),
            triangles,
            image: if self.enabled {
                self.image.clone()
            } else {
                None
            },
            inverted: self.enabled && self.inverted,
            excluded_parts: self.excluded_parts.clone(),
            excluded_faces,
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeProtection {
    pub mesh_hash: String,
    /// None admits every face; an empty list admits none. Lists are sorted/unique.
    pub triangles: Option<Vec<u32>>,
    pub image: Option<String>,
    pub inverted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_parts: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_faces: Vec<u32>,
}

impl StrokeProtection {
    pub fn validate(&self, project: &AssetProject) -> Result<(), String> {
        self.validate_cancellable(project, &|| false)
    }
    pub fn validate_cancellable(
        &self,
        project: &AssetProject,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if self.mesh_hash != project.mesh.sha256 {
            return Err(
                "Paint protection mesh is stale; capture the current selection again".into(),
            );
        }
        if self.excluded_parts.len() > 4096
            || self.excluded_parts.windows(2).any(|v| v[0] >= v[1])
            || self
                .excluded_parts
                .iter()
                .any(|&id| id as usize >= project.mesh.parts.len())
        {
            return Err(
                "Stroke excluded parts must be sorted, unique and inside the current mesh".into(),
            );
        }
        let mut previous = None;
        for chunk in self.excluded_faces.chunks(4096) {
            if cancel() {
                return Err("Paint protection validation cancelled".into());
            }
            for &face in chunk {
                if face as usize >= project.mesh.triangles.len()
                    || previous.is_some_and(|id| id >= face)
                {
                    return Err(
                        "Stroke excluded faces must be sorted, unique and inside the current mesh"
                            .into(),
                    );
                }
                previous = Some(face);
            }
        }
        if let Some(triangles) = &self.triangles {
            if triangles.len() > project.mesh.triangles.len() {
                return Err("Paint protection face count exceeds the mesh".into());
            }
            let mut previous = None;
            for chunk in triangles.chunks(4096) {
                if cancel() {
                    return Err("Paint protection validation cancelled".into());
                }
                for &face in chunk {
                    if face as usize >= project.mesh.triangles.len()
                        || previous.is_some_and(|p| p >= face)
                    {
                        return Err("Paint protection faces must be sorted, unique and inside the current mesh".into());
                    }
                    previous = Some(face);
                }
            }
        }
        if let Some(image) = &self.image {
            require_mask_image(project, image)?;
        }
        Ok(())
    }

    pub fn heap_bytes(&self) -> usize {
        self.mesh_hash
            .capacity()
            .saturating_add(self.excluded_faces.capacity().saturating_mul(4))
            .saturating_add(self.excluded_parts.capacity().saturating_mul(4))
            .saturating_add(
                self.triangles
                    .as_ref()
                    .map_or(0, |v| v.capacity().saturating_mul(4)),
            )
            .saturating_add(self.image.as_ref().map_or(0, String::capacity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paint_protection_rejects_material_sampling_captures_as_mask_images() {
        let mesh = super::super::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "mask type",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [32, 16]).unwrap();
        project.resources.insert(
            "capture".into(),
            std::sync::Arc::new(super::super::Resource {
                name: "material capture".into(),
                sha256: "capture".into(),
                provenance: None,
                bytes: std::sync::Arc::new(b"TWSAMP01".to_vec()),
            }),
        );
        let settings = QuickMaskSettings {
            enabled: true,
            image: Some("capture".into()),
            ..Default::default()
        };
        assert!(settings.validate(&project).is_err());
        let stroke:super::super::Stroke=serde_json::from_value(serde_json::json!({"evaluator_version":2,
            "reference_resolution":[32,16],"mode":"paint","brush":super::super::Brush::default(),
            "path":{"space":"uv","points":[[0.5,0.5,1.0]]},"protection":{
                "mesh_hash":project.mesh.sha256,"triangles":null,"image":"capture","inverted":false}})).unwrap();
        assert!(project.validate_strokes(&[stroke]).is_err());
    }
    #[test]
    fn paint_protection_validation_observes_cancellation_inside_large_face_lists() {
        let mesh = super::super::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "protection",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [32, 16]).unwrap();
        let mesh = std::sync::Arc::make_mut(&mut project.mesh);
        mesh.triangles = vec![mesh.triangles[0].clone(); 20000];
        let stroke:super::super::Stroke=serde_json::from_value(serde_json::json!({"evaluator_version":2,
            "reference_resolution":[32,16],"mode":"paint","brush":super::super::Brush::default(),
            "path":{"space":"uv","points":[[0.5,0.5,1.0]]},
            "protection":{"mesh_hash":mesh.sha256,"triangles":(0..20000).collect::<Vec<u32>>(),"image":null,"inverted":false}})).unwrap();
        let calls = std::cell::Cell::new(0);
        assert!(
            project
                .validate_strokes_cancellable(&[stroke], &|| {
                    calls.set(calls.get() + 1);
                    calls.get() >= 4
                })
                .is_err()
        );
    }
}
