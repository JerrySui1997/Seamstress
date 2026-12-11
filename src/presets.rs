use crate::document::{Axes, Document, Emphasis, Operation};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workflow {
    pub version: u32,
    pub name: String,
    pub effects: Vec<crate::document::Layer>,
}
impl Workflow {
    pub fn capture(document: &Document) -> Self {
        Self {
            version: if document.reconstruction_ids().is_empty() {
                1
            } else {
                2
            },
            name: document.name.clone(),
            effects: document
                .layers
                .iter()
                .cloned()
                .map(|mut layer| {
                    strip_source_state(&mut layer.operation);
                    layer
                })
                .collect(),
        }
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut workflow: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !matches!(workflow.version, 1 | 2) || workflow.effects.len() > 128 {
            return Err("Unsupported workflow version or layer count".into());
        }
        for layer in &mut workflow.effects {
            if let Operation::Reconstruction { settings, .. } = &layer.operation {
                crate::reconstruction::validate_settings(settings)?;
            }
            strip_source_state(&mut layer.operation);
        }
        Ok(workflow)
    }
    pub fn apply_to(&self, document: &mut Document) -> Result<(), String> {
        if !matches!(self.version, 1 | 2)
            || self.effects.len() > 128
            || document.next_id == 0
            || document.next_id > u64::MAX - self.effects.len() as u64 - 1
        {
            return Err("Invalid workflow".into());
        }
        // Validate the replacement before mutating the target document.
        let mut replacement = document.clone();
        replacement.layers.clear();
        replacement.reconstruction = None;
        for effect in &self.effects {
            let mut operation = effect.operation.clone();
            strip_source_state(&mut operation);
            replacement.add(&effect.name, operation)?;
            replacement.layers.last_mut().unwrap().enabled = effect.enabled;
        }
        *document = replacement;
        Ok(())
    }
}
fn strip_source_state(operation: &mut Operation) {
    if let Operation::Reconstruction { state, sources, .. } = operation {
        *state = None;
        *sources = Default::default();
    }
}
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}
pub fn catalog() -> Vec<Preset> {
    vec![
        Preset {
            id: "painted",
            name: "Painted surface",
            description: "Diagnose borders, then test source-preserving cuts. Preserve broad painted colour masses.",
        },
        Preset {
            id: "organic",
            name: "Irregular surface",
            description: "Cuts followed by seeded stochastic variation. Best for plaster, stone and irregular paint.",
        },
        Preset {
            id: "grain",
            name: "Directional grain",
            description: "Preserve orientation and test boundaries without rotating or mirroring the artwork.",
        },
        Preset {
            id: "roof",
            name: "Structured roof preparation",
            description: "Inspect joint correspondence first. Alignment is bypassed until you place and verify its corners; courses remain unverified.",
        },
        Preset {
            id: "diagnosis",
            name: "Diagnosis only",
            description: "Inspect the unchanged source. Measurement is not proof of seamlessness.",
        },
    ]
}
pub fn apply(document: &mut Document, id: &str) -> Result<(), String> {
    if !catalog().iter().any(|p| p.id == id) {
        return Err(format!("Unknown preset {id}"));
    }
    if document.next_id > u64::MAX - 4 {
        return Err("Layer identities exhausted".into());
    }
    document.layers.clear();
    document.reconstruction = None;
    document.add(
        "Source diagnosis",
        Operation::Diagnose {
            expected_columns: None,
        },
    )?;
    if id == "roof" {
        document.add(
            "Place verified source corners",
            Operation::Perspective {
                corners: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
            },
        )?;
        document.layers.last_mut().unwrap().enabled = false;
    }
    if id != "diagnosis" {
        document.add(
            "Periodic source cuts",
            Operation::Cuts {
                overlap: [None, None],
                axes: Axes::Both,
                emphasis: if id == "roof" {
                    Emphasis::Structured
                } else if id == "grain" {
                    Emphasis::Directional
                } else {
                    Emphasis::Painted
                },
                feather: 1,
                mask: None,
            },
        )?;
    }
    if id == "organic" {
        // Keep the starting workflow immediately usable on large sources too.
        // This chooses an initial setting, never rewrites an authored layer.
        use base64::Engine as _;
        let large = document
            .source
            .as_ref()
            .and_then(|a| {
                base64::engine::general_purpose::STANDARD
                    .decode(&a.encoded_base64)
                    .ok()
            })
            .and_then(|bytes| {
                image::ImageReader::new(std::io::Cursor::new(bytes))
                    .with_guessed_format()
                    .ok()?
                    .into_dimensions()
                    .ok()
            })
            .is_some_and(|(w, h)| w as u64 * h as u64 > 10_000_000);
        document.add(
            "Stochastic paint variation",
            Operation::Stochastic {
                seed: 42,
                scale: if large { 1 } else { 2 },
                sharpness: 4.,
                restore_luminance: true,
            },
        )?;
    }
    Ok(())
}
