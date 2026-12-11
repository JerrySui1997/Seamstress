//! Bounded donor copies. Each operation samples its own immutable pre-operation image.
use super::*;

pub fn apply(
    source: &Pixels,
    graph: &PatternGraph,
    repairs: &[Repair],
    cancel: &dyn Fn() -> bool,
) -> Result<(Pixels, PatternGraph, Pixels), String> {
    super::relief::validate_image(source, None)?;
    super::relief::validate_graph(source, graph)?;
    super::graph::validate(graph)?;
    cancelled(cancel)?;
    let mut colour = source.clone();
    let mut graph = graph.clone();
    let mut mask = vec![0.; source.width * source.height];
    for repair in repairs {
        cancelled(cancel)?;
        if repair
            .region
            .is_some_and(|id| !graph.regions.iter().any(|r| r.id == id))
        {
            return Err("Repair selection refers to an absent region".into());
        }
        let [l, t, r, b] = repair.rect.map(|v| v as usize);
        if l >= r || t >= b || r > source.width || b > source.height {
            return Err("Repair rectangle is outside the source".into());
        }
        let locked: std::collections::BTreeSet<_> = graph
            .regions
            .iter()
            .filter(|r| r.locked)
            .map(|r| r.id)
            .collect();
        for y in t..b {
            cancelled(cancel)?;
            for x in l..r {
                let id = graph.labels[y * source.width + x];
                if repair.region.is_none_or(|selected| selected == id) && locked.contains(&id) {
                    return Err("Repair would overwrite a locked region".into());
                }
            }
        }
        // Validate the entire selected donor footprint before applying anything.
        let donor = |x: usize, y: usize| -> Result<(usize, usize), String> {
            let sx = x as i64 + repair.offset[0] as i64;
            let sy = y as i64 + repair.offset[1] as i64;
            if graph.periodic {
                Ok((
                    sx.rem_euclid(source.width as i64) as usize,
                    sy.rem_euclid(source.height as i64) as usize,
                ))
            } else if sx < 0 || sy < 0 || sx >= source.width as i64 || sy >= source.height as i64 {
                Err("Repair donor is outside non-periodic source".into())
            } else {
                Ok((sx as usize, sy as usize))
            }
        };
        let before = colour.clone();
        let old_labels = graph.labels.clone();
        let old_confidence = graph.confidence.clone();
        let mut labels = (*old_labels).clone();
        let mut confidence = (*old_confidence).clone();
        for y in t..b {
            cancelled(cancel)?;
            for x in l..r {
                let i = y * source.width + x;
                if repair.region.is_some_and(|id| old_labels[i] != id) {
                    continue;
                }
                let (sx, sy) = donor(x, y)?;
                let j = sy * source.width + sx;
                let dst = i * source.channels;
                colour.data[dst..dst + source.channels].copy_from_slice(before.pixel(sx, sy));
                labels[i] = old_labels[j];
                confidence[i] = old_confidence[j];
                mask[i] = 1.;
            }
        }
        graph.labels = Arc::new(labels);
        graph.confidence = Arc::new(confidence);
    }
    // Derive adjacency from the revised categorical image; identities remain stable.
    if !repairs.is_empty() {
        let mut edges = std::collections::BTreeSet::new();
        for y in 0..graph.height {
            cancelled(cancel)?;
            for x in 0..graph.width {
                let a = graph.labels[y * graph.width + x];
                for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                    if !graph.periodic && (nx >= graph.width || ny >= graph.height) {
                        continue;
                    }
                    let b = graph.labels[(ny % graph.height) * graph.width + nx % graph.width];
                    if a != b && a != 0 && b != 0 {
                        edges.insert([a.min(b), a.max(b)]);
                    }
                }
            }
        }
        graph.adjacency = edges.into_iter().collect();
        // A piece copied away entirely has no rendered footprint. Preserve the
        // authored graph upstream; prune only vanished output IDs and constraints.
        let used: std::collections::BTreeSet<_> =
            graph.labels.iter().copied().filter(|id| *id != 0).collect();
        graph.regions.retain(|r| used.contains(&r.id));
        graph
            .overlaps
            .retain(|o| used.contains(&o.upper) && used.contains(&o.lower));
        super::graph::validate(&graph)?;
    }
    Ok((
        colour,
        graph,
        Pixels::new(source.width, source.height, 1, mask)?,
    ))
}
