//! Restore accepted layer material and carry its categorical geometry through the stack.
use super::*;
use crate::{
    cuts::CutStep,
    document::{Axes, Operation},
    pixels::MapKind,
};

/// Decode portable maps on the evaluating worker. Colour is copied from the current
/// float input and repaired there, so saving a PNG never quantizes untouched pixels.
pub fn load(
    source: &Pixels,
    branch: &ReconstructionBranch,
    cancel: &dyn Fn() -> bool,
) -> Result<MaterialBundle, String> {
    cancelled(cancel)?;
    validate_settings(&branch.settings)?;
    graph::validate(&branch.graph)?;
    relief::validate_graph(source, &branch.graph)?;
    if input_hash(source) != branch.input_hash {
        return Err("Saved reconstruction input does not match the layer input".into());
    }
    let stored = branch
        .bundle
        .as_ref()
        .ok_or("Reconstruction has no accepted material maps")?;
    if stored.settings_hash != settings_hash(branch) {
        return Err("Saved material does not match its settings or authored graph".into());
    }
    let decode = |name: &str, channels: Option<usize>| -> Result<Arc<Pixels>, String> {
        cancelled(cancel)?;
        let map = stored
            .maps
            .get(name)
            .ok_or_else(|| format!("Saved material is missing {name}"))?;
        let image = crate::engine::decode_asset(map)?;
        relief::validate_image(&image, channels)?;
        if image.width != source.width
            || image.height != source.height
            || image.data.iter().any(|v| !(0. ..=1.).contains(v))
        {
            return Err(format!(
                "Saved {name} map has invalid dimensions or samples"
            ));
        }
        Ok(Arc::new(image))
    };
    // Validate every mandatory portable map, including the colour checksum, even
    // though the float colour is reconstructed independently below.
    decode("colour", Some(source.channels))?;
    let height = decode("height", Some(1))?;
    decode("normal", Some(3))?;
    let (colour, graph, _) = repair::apply(source, &branch.graph, &branch.repairs, cancel)?;
    let mut feature_masks = BTreeMap::new();
    for name in stored.maps.keys().filter(|n| n.starts_with("feature_")) {
        feature_masks.insert(name[8..].into(), decode(name, Some(1))?);
    }
    let normal = Arc::new(relief::normals_from_height(
        &height,
        effective_scale(&branch.settings, &stored.metrics),
        graph.periodic,
        cancel,
    )?);
    Ok(MaterialBundle {
        graph: Arc::new(graph),
        colour: Arc::new(colour),
        height,
        normal,
        lines: decode("lines", Some(1))?,
        ink: decode("ink", Some(4))?,
        repair_mask: decode("repair_mask", Some(1))?,
        confidence: decode("confidence", Some(1))?,
        feature_masks,
        metrics: stored.metrics.clone(),
    })
}

fn effective_scale(settings: &ReconstructionSettings, metrics: &BundleMetrics) -> f32 {
    settings.relief_scale
        * metrics
            .notes
            .iter()
            .find_map(|n| n.strip_prefix("height_encoding:"))
            .and_then(|n| serde_json::from_str::<[f32; 2]>(n).ok())
            .map(|v| v[1])
            .unwrap_or(1.)
}

pub(crate) fn finish(
    bundle: &mut MaterialBundle,
    settings: &ReconstructionSettings,
    colour: Arc<Pixels>,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    bundle.colour = colour;
    bundle.normal = Arc::new(relief::normals_from_height(
        &bundle.height,
        effective_scale(settings, &bundle.metrics),
        bundle.graph.periodic,
        cancel,
    )?);
    Ok(())
}

pub(crate) fn transform(
    bundle: &mut MaterialBundle,
    operation: &Operation,
    colour: Arc<Pixels>,
    steps: &[CutStep],
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let geometric = matches!(
        operation,
        Operation::Crop { .. }
            | Operation::Perspective { .. }
            | Operation::Grid { .. }
            | Operation::Cuts { .. }
            | Operation::Stochastic { .. }
    );
    if !geometric {
        if (colour.width, colour.height) != (bundle.height.width, bundle.height.height) {
            return Err(
                "Python effect changed dimensions without declaring material-map correspondence"
                    .into(),
            );
        }
        bundle.colour = colour;
        return Ok(());
    }
    let apply = |image: &Pixels| -> Result<Arc<Pixels>, String> {
        cancelled(cancel)?;
        Ok(Arc::new(match operation {
            Operation::Crop { rect } => image.crop(*rect)?,
            Operation::Perspective { corners } => {
                crate::alignment::perspective(image, *corners, MapKind::Data)?
            }
            Operation::Grid { points } => crate::alignment::grid(image, points, MapKind::Data)?,
            Operation::Cuts { .. } => crate::cuts::replay(image, steps, MapKind::Data)?,
            Operation::Stochastic {
                seed,
                scale,
                sharpness,
                ..
            } => crate::stochastic::synthesize(
                image,
                *seed,
                *scale,
                *sharpness,
                false,
                MapKind::Data,
            )?,
            _ => unreachable!(),
        }))
    };
    let old = &bundle.graph;
    let labels = match operation {
        Operation::Crop { rect } => {
            let [l, t, r, b] = rect.map(|v| v as usize);
            (t..b)
                .flat_map(|y| {
                    old.labels[y * old.width + l..y * old.width + r]
                        .iter()
                        .copied()
                })
                .collect()
        }
        Operation::Perspective { corners } => {
            crate::alignment::perspective_labels(&bundle.height, &old.labels, *corners)?
        }
        Operation::Grid { points } => {
            crate::alignment::grid_labels(&bundle.height, &old.labels, points)?
        }
        Operation::Cuts { .. } => cut_labels(&old.labels, old.width, old.height, steps),
        Operation::Stochastic {
            seed,
            scale,
            sharpness,
            ..
        } => crate::stochastic::synthesize_labels(
            &old.labels,
            old.width,
            old.height,
            *seed,
            *scale,
            *sharpness,
        )?,
        _ => unreachable!(),
    };
    bundle.height = apply(&bundle.height)?;
    bundle.lines = apply(&bundle.lines)?;
    bundle.ink = apply(&bundle.ink)?;
    bundle.repair_mask = apply(&bundle.repair_mask)?;
    bundle.confidence = apply(&bundle.confidence)?;
    for feature in bundle.feature_masks.values_mut() {
        *feature = apply(feature)?;
    }
    let mut graph = (**old).clone();
    graph.width = colour.width;
    graph.height = colour.height;
    graph.labels = Arc::new(labels);
    graph.confidence = Arc::new(bundle.confidence.data.clone());
    if !graph.overlaps.is_empty() {
        graph.overlaps.clear();
        bundle.metrics.notes.push("Overlap rectangles remain authored at the Reconstruction layer; transformed output retains categorical IDs".into());
    }
    graph::rebuild(&mut graph)?;
    bundle.graph = Arc::new(graph);
    bundle.colour = colour;
    if matches!(operation, Operation::Stochastic { .. }) {
        bundle.metrics.notes.push("Variation blends multiple geometry contributors; categorical IDs select the greatest-weight contributor without merging identities".into());
    }
    bundle.metrics.regions = bundle.graph.regions.len();
    Ok(())
}

fn cut_labels(labels: &[u32], mut width: usize, mut height: usize, steps: &[CutStep]) -> Vec<u32> {
    let mut labels = labels.to_vec();
    for step in steps {
        let (w, h) = if step.axis == Axes::Y {
            (height, width)
        } else {
            (width, height)
        };
        let (nw, nh) = if step.axis == Axes::Y {
            (h, w - step.overlap)
        } else {
            (w - step.overlap, h)
        };
        let mut next = vec![0; nw * nh];
        for y in 0..h {
            for x in 0..w - step.overlap {
                let sx = if x < step.overlap && x < step.path[y] {
                    w - step.overlap + x
                } else {
                    x
                };
                let src = if step.axis == Axes::Y {
                    sx * width + y
                } else {
                    y * width + sx
                };
                let dst = if step.axis == Axes::Y {
                    x * nw + y
                } else {
                    y * nw + x
                };
                next[dst] = labels[src];
            }
        }
        labels = next;
        width = nw;
        height = nh;
    }
    labels
}
