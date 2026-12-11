use crate::{
    cuts::CutStep,
    document::{Document, Operation},
    pixels::{MapKind, Pixels},
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    Operation { operation: Operation },
    Cuts { steps: Vec<CutStep> },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recipe {
    pub version: u32,
    pub source_size: [usize; 2],
    pub steps: Vec<Step>,
}
pub fn compile(document: &Document) -> Result<Recipe, String> {
    if document
        .active()
        .any(|layer| matches!(layer.operation, Operation::Reconstruction { .. }))
    {
        return Err("Reconstruction is a material operation; use material bundle export instead of a shared companion-map recipe.".into());
    }
    if document
        .active()
        .any(|l| matches!(l.operation, Operation::PythonEffect { .. }))
    {
        return Err("Custom Python effects have no declared companion-map replay semantics. Bypass them before compiling a shared recipe.".into());
    }
    let result = crate::engine::evaluate(document, MapKind::Colour, &|| false)?;
    let mut steps = vec![];
    for (index, layer) in document.layers.iter().enumerate() {
        if !layer.enabled {
            continue;
        }
        match &layer.operation {
            Operation::Diagnose { .. } => {}
            Operation::Cuts {
                overlap,
                axes,
                emphasis,
                feather,
                mask,
            } => {
                let input = if index == 0 {
                    &result.source
                } else {
                    &result.stages[index - 1].1
                };
                let mask = mask
                    .as_ref()
                    .map(|a| crate::engine::decode_asset(a))
                    .transpose()?;
                let (_, cuts) = crate::cuts::apply_protected(
                    input,
                    *overlap,
                    *axes,
                    *emphasis,
                    *feather,
                    mask.as_ref(),
                )?;
                steps.push(Step::Cuts { steps: cuts });
            }
            operation => steps.push(Step::Operation {
                operation: operation.clone(),
            }),
        }
    }
    Ok(Recipe {
        version: 1,
        source_size: [result.source.width, result.source.height],
        steps,
    })
}
pub fn replay(source: &Pixels, recipe: &Recipe, kind: MapKind) -> Result<Pixels, String> {
    if recipe.version != 1
        || recipe.source_size != [source.width, source.height]
        || recipe.steps.len() > 128
    {
        return Err("Recipe version or original source footprint does not match".into());
    }
    if kind == MapKind::Normal && source.channels != 3 {
        return Err("Tangent normal replay requires exactly three channels".into());
    }
    let mut out = source.clone();
    for step in &recipe.steps {
        out = match step {
            Step::Cuts { steps } => crate::cuts::replay(&out, steps, kind)?,
            Step::Operation { operation } => match operation {
                Operation::Crop { rect } => out.crop(*rect)?,
                Operation::Perspective { corners } => {
                    crate::alignment::perspective(&out, *corners, kind)?
                }
                Operation::Grid { points } => crate::alignment::grid(&out, points, kind)?,
                Operation::Stochastic {
                    seed,
                    scale,
                    sharpness,
                    restore_luminance,
                } => crate::stochastic::synthesize(
                    &out,
                    *seed,
                    *scale,
                    *sharpness,
                    *restore_luminance,
                    kind,
                )?,
                Operation::PeriodicSmooth => {
                    if kind != MapKind::Colour {
                        return Err("A global colour-correction recipe cannot run on packed data or normal maps".into());
                    }
                    crate::smooth::periodic(&out)?
                }
                Operation::Diagnose { .. } => out,
                Operation::Reconstruction { .. } => {
                    return Err("Unresolved Reconstruction material stage cannot replay as a companion-map recipe; use material bundle export.".into());
                }
                _ => return Err("Unsupported or unresolved companion recipe stage".into()),
            },
        };
    }
    Ok(out)
}
