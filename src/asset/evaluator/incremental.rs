//! Bounded, transactional preview reuse. Full evaluation never consults this cache.
use super::*;
use crate::asset::runtime::MaterialMaps;

#[cfg(test)]
mod dirty_tests;

pub const PREVIEW_MAP_BUDGET: usize = 512 * 1024 * 1024;
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct EvaluationStats {
    pub tile_submissions: u64,
    pub reused_sets: usize,
    pub reused_channels: usize,
    pub retained_map_bytes: usize,
}
#[derive(Default)]
pub struct PreviewCache {
    project: Option<Arc<AssetProject>>,
    maps: MaterialMaps,
    stats: EvaluationStats,
}
impl PreviewCache {
    pub fn stats(&self) -> &EvaluationStats {
        &self.stats
    }
    pub fn evaluate(
        &mut self,
        evaluator: &mut GpuEvaluator,
        project: Arc<AssetProject>,
        limit: u32,
        cancel: &dyn Fn() -> bool,
    ) -> Result<MaterialMaps, String> {
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        project.validate(u64::MAX)?;
        let pixels_per_set = (PREVIEW_MAP_BUDGET / 128) / project.texture_sets.len().max(1);
        let limit = limit
            .clamp(1, 2048)
            .min((pixels_per_set as f64).sqrt().floor() as u32);
        let mut maps = BTreeMap::new();
        let mut stats = EvaluationStats::default();
        for set in &project.texture_sets {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            let ratio = (limit as f64 / set.resolution[0].max(set.resolution[1]) as f64).min(1.);
            let resolution = set
                .resolution
                .map(|n| (n as f64 * ratio).round().max(1.) as u32);
            let previous = self
                .maps
                .get(&set.id)
                .filter(|m| m.resolution == resolution);
            let dirty = match (&self.project, previous) {
                (Some(old), Some(_)) => Dirty::between(old, &project, set, resolution, cancel)?,
                _ => Dirty::full(resolution),
            };
            let evaluated = if dirty.is_empty() {
                stats.reused_sets += 1;
                stats.reused_channels += 8;
                previous.expect("unchanged requires prior maps").clone()
            } else {
                Arc::new(evaluator.evaluate_dirty(
                    &project,
                    set.id,
                    resolution,
                    EvaluationReuse {
                        previous: previous.map(Arc::as_ref),
                        previous_resident: None,
                        dirty: &dirty,
                        stats: &mut stats,
                        preparation: true,
                        trace_revision: None,
                    },
                    cancel,
                )?)
            };
            stats.retained_map_bytes += resolution[0] as usize * resolution[1] as usize * 128;
            maps.insert(set.id, evaluated);
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        // Commit only complete requests. Maps shared with the session count once.
        // Replacements may temporarily retain another 512 MiB. A session still
        // displaying an older accepted generation can pin a further 512 MiB.
        // The worker's single result mailbox shares the latest cache maps.
        self.project = Some(project);
        self.maps = maps.clone();
        self.stats = stats;
        Ok(maps)
    }
}

pub(super) struct Dirty {
    resolution: [u32; 2],
    tiles: [Vec<bool>; 8],
}
impl Dirty {
    fn new(resolution: [u32; 2], value: bool) -> Self {
        let count = (resolution[0].div_ceil(TILE) * resolution[1].div_ceil(TILE)) as usize;
        Self {
            resolution,
            tiles: std::array::from_fn(|_| vec![value; count]),
        }
    }
    pub(super) fn full(resolution: [u32; 2]) -> Self {
        Self::new(resolution, true)
    }
    pub(super) fn is_empty(&self) -> bool {
        self.tiles.iter().all(|t| !t.contains(&true))
    }
    pub(super) fn channel_dirty(&self, channel: usize) -> bool {
        self.tiles[channel].contains(&true)
    }
    pub(super) fn channel_full(&self, channel: usize) -> bool {
        self.tiles[channel].iter().all(|value| *value)
    }
    pub(super) fn intersects(&self, channel: usize, x: u32, y: u32, w: u32, h: u32) -> bool {
        let cols = self.resolution[0].div_ceil(TILE);
        (y / TILE..=(y + h - 1) / TILE).any(|row| {
            (x / TILE..=(x + w - 1) / TILE)
                .any(|col| self.tiles[channel][(row * cols + col) as usize])
        })
    }
    fn bounds(&mut self, channel: Channel, low: [f32; 2], high: [f32; 2], halo: f32) {
        let [width, height] = self.resolution.map(|n| n as f32);
        let left = (low[0] * width - halo - 1.).floor().max(0.) as u32;
        let right = (high[0] * width + halo + 1.).ceil().min(width) as u32;
        let top = ((1. - high[1]) * height - halo - 1.).floor().max(0.) as u32;
        let bottom = ((1. - low[1]) * height + halo + 1.).ceil().min(height) as u32;
        if left >= right || top >= bottom {
            return;
        }
        let cols = self.resolution[0].div_ceil(TILE);
        for row in top / TILE..=(bottom - 1) / TILE {
            for col in left / TILE..=(right - 1) / TILE {
                self.tiles[channel as usize][(row * cols + col) as usize] = true;
            }
        }
    }
    fn stroke(
        &mut self,
        project: &AssetProject,
        material: u32,
        stroke: &Stroke,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if stroke.particles.is_some() {
            for channel in stroke.affected_channels() {
                self.tiles[channel as usize].fill(true);
                if channel == Channel::Height {
                    self.tiles[Channel::Normal as usize].fill(true);
                }
            }
            return Ok(());
        }

        let mut bounds = Vec::new();
        let scatter = if stroke.evaluator_version == 2 {
            stroke.brush.dynamics.position_jitter
        } else {
            0.
        };
        match &stroke.path {
            StrokePath::UvStabilized(_) | StrokePath::SurfaceStabilized(_) => {
                for channel in stroke.affected_channels() {
                    self.tiles[channel as usize].fill(true);
                    if channel == Channel::Height {
                        self.tiles[Channel::Normal as usize].fill(true);
                    }
                }
                return Ok(());
            }
            StrokePath::Uv { points } => {
                let radius = stroke
                    .reference_resolution
                    .map(|n| stroke.brush.radius * (1. + scatter) / n as f32);
                let mut low = [f32::INFINITY; 2];
                let mut high = [f32::NEG_INFINITY; 2];
                for (index, p) in points.iter().enumerate() {
                    if index % COMPARE_ITEMS == 0 {
                        check_cancel(cancel)?;
                    }
                    for axis in 0..2 {
                        low[axis] = low[axis].min(p[axis] - radius[axis]);
                        high[axis] = high[axis].max(p[axis] + radius[axis]);
                    }
                }
                bounds.push((low, high));
            }
            StrokePath::UvPolygon { points } => {
                let mut low = [f32::INFINITY; 2];
                let mut high = [f32::NEG_INFINITY; 2];
                for (index, p) in points.iter().enumerate() {
                    if index % COMPARE_ITEMS == 0 {
                        check_cancel(cancel)?;
                    }
                    for axis in 0..2 {
                        low[axis] = low[axis].min(p[axis]);
                        high[axis] = high[axis].max(p[axis]);
                    }
                }
                bounds.push((low, high));
            }
            StrokePath::SurfaceBrushFrame(_) => {
                // Footprint metadata is optional. Large plans conservatively dirty
                // the affected channels instead of retaining a second replay buffer.
                let count =
                    crate::asset::brush_geometry::frame_stamp_count_bound(project, stroke, cancel)?;
                if count
                    .saturating_mul(std::mem::size_of::<crate::asset::brush_geometry::FrameStamp>())
                    > 64 * 1024 * 1024
                {
                    for channel in stroke.affected_channels() {
                        self.tiles[channel as usize].fill(true);
                        if channel == Channel::Height {
                            self.tiles[Channel::Normal as usize].fill(true);
                        }
                    }
                    return Ok(());
                }
                let plan =
                    crate::asset::brush_geometry::plan_frame_stroke(project, stroke, cancel)?;
                let mut low = [f32::INFINITY; 3];
                let mut high = [f32::NEG_INFINITY; 3];
                for stamp in plan.stamps {
                    check_cancel(cancel)?;
                    for axis in 0..3 {
                        low[axis] = low[axis].min(stamp.bounds.0[axis]);
                        high[axis] = high[axis].max(stamp.bounds.1[axis]);
                    }
                }
                for t in &project.mesh.triangles {
                    check_cancel(cancel)?;
                    if t.material != material {
                        continue;
                    }
                    let vertices = t.vertices.map(|i| &project.mesh.vertices[i as usize]);
                    let intersects = (0..3).all(|axis| {
                        let min = vertices
                            .iter()
                            .map(|v| v.position[axis])
                            .fold(f32::INFINITY, f32::min);
                        let max = vertices
                            .iter()
                            .map(|v| v.position[axis])
                            .fold(f32::NEG_INFINITY, f32::max);
                        // surface() accepts barycentrics down to -1e-6.
                        // Include their possible extrapolation and f32 rounding.
                        let halo =
                            0.000002 * (max - min) + 8. * f32::EPSILON * min.abs().max(max.abs());
                        min - halo <= high[axis] && max + halo >= low[axis]
                    });
                    if intersects {
                        let mut uv_low = [f32::INFINITY; 2];
                        let mut uv_high = [f32::NEG_INFINITY; 2];
                        for v in vertices {
                            for axis in 0..2 {
                                uv_low[axis] = uv_low[axis].min(v.uv[axis]);
                                uv_high[axis] = uv_high[axis].max(v.uv[axis]);
                            }
                        }
                        bounds.push((uv_low, uv_high));
                    }
                }
            }
            StrokePath::Surface {
                mesh_hash,
                points,
                radius_world,
            }
            | StrokePath::SurfaceBrush(SurfaceBrushPath {
                mesh_hash,
                points,
                radius_world,
                ..
            }) => {
                // Every interpolated stamp lies inside the path's world AABB.
                // Preserve the legacy 1.25r bound. Explicit reach adds its
                // authored depth to the tangent radius and scatter in each axis.
                let expansion = match &stroke.path {
                    StrokePath::SurfaceBrush(path) => 1. + path.reach.depth_radius + scatter,
                    _ => 1.25 + scatter,
                };
                let mut low = [f32::INFINITY; 3];
                let mut high = [f32::NEG_INFINITY; 3];
                for p in points {
                    if cancel() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    let hit = project
                        .mesh
                        .surface_point(mesh_hash, p.triangle, p.barycentric)?;
                    for axis in 0..3 {
                        low[axis] = low[axis].min(hit.position[axis] - radius_world * expansion);
                        high[axis] = high[axis].max(hit.position[axis] + radius_world * expansion);
                    }
                }
                for t in &project.mesh.triangles {
                    check_cancel(cancel)?;
                    if t.material != material {
                        continue;
                    }
                    let vertices = t.vertices.map(|i| &project.mesh.vertices[i as usize]);
                    let intersects = (0..3).all(|axis| {
                        let min = vertices
                            .iter()
                            .map(|v| v.position[axis])
                            .fold(f32::INFINITY, f32::min);
                        let max = vertices
                            .iter()
                            .map(|v| v.position[axis])
                            .fold(f32::NEG_INFINITY, f32::max);
                        // surface() accepts barycentrics down to -1e-6.
                        // Include their possible extrapolation and f32 rounding.
                        let halo =
                            0.000002 * (max - min) + 8. * f32::EPSILON * min.abs().max(max.abs());
                        min - halo <= high[axis] && max + halo >= low[axis]
                    });
                    if intersects {
                        let mut uv_low = [f32::INFINITY; 2];
                        let mut uv_high = [f32::NEG_INFINITY; 2];
                        for v in vertices {
                            for axis in 0..2 {
                                uv_low[axis] = uv_low[axis].min(v.uv[axis]);
                                uv_high[axis] = uv_high[axis].max(v.uv[axis]);
                            }
                        }
                        bounds.push((uv_low, uv_high));
                    }
                }
            }
        }
        for (low, high) in bounds {
            check_cancel(cancel)?;
            for channel in stroke.affected_channels() {
                self.bounds(channel, low, high, 0.);
                if channel == Channel::Height {
                    self.bounds(Channel::Normal, low, high, 1.);
                }
            }
        }
        Ok(())
    }
    pub(super) fn between(
        old: &AssetProject,
        new: &AssetProject,
        set: &TextureSet,
        resolution: [u32; 2],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        check_cancel(cancel)?;
        let Ok(previous) = old.texture_set(set.id) else {
            return Ok(Self::full(resolution));
        };
        if !same_mesh(&old.mesh, &new.mesh, cancel)?
            || !same_resources(old, new, cancel)?
            || !same_selections(old, new, cancel)?
            || previous.material != set.material
            || previous.resolution != set.resolution
            || previous.layers.len() != set.layers.len()
        {
            return Ok(Self::full(resolution));
        }
        let mut dirty = Self::new(resolution, false);
        let mut changed = Vec::new();
        let mut visibility_changed = false;
        for (a, b) in previous.layers.iter().zip(&set.layers) {
            check_cancel(cancel)?;
            if !same_layer_settings(a, b, cancel)? {
                return Ok(Self::full(resolution));
            }
            if let (
                MaterialOperation::Paint {
                    strokes: a_strokes, ..
                },
                MaterialOperation::Paint {
                    strokes: b_strokes, ..
                },
            ) = (&a.operation, &b.operation)
            {
                for index in 0..a_strokes.len().max(b_strokes.len()) {
                    check_cancel(cancel)?;
                    let a = a_strokes.get(index);
                    let b = b_strokes.get(index);
                    let equal = match (a, b) {
                        (Some(a), Some(b)) => same_stroke(a, b, cancel)?,
                        _ => false,
                    };
                    if !equal {
                        changed.extend(a);
                        changed.extend(b);
                    }
                }
            }
            if a.enabled != b.enabled {
                if set
                    .layers
                    .iter()
                    .any(|layer| matches!(layer.operation, MaterialOperation::MeshMaps(_)))
                {
                    // Data-provider visibility, including ancestor groups, can
                    // change every semantic-map consumer in this set.
                    return Ok(Self::full(resolution));
                }
                visibility_changed = true;
                // Visibility changes only affect the channels selected by this
                // layer (including a group's output). Height additionally feeds
                // the final derived normal map.
                for &channel in a.channels.keys().chain(b.channels.keys()) {
                    dirty.tiles[channel as usize].fill(true);
                    if channel == Channel::Height {
                        dirty.tiles[Channel::Normal as usize].fill(true);
                    }
                }
            }
        }
        if (visibility_changed || !changed.is_empty())
            && requires_height(previous, cancel)? != requires_height(set, cancel)?
        {
            // Enabling/disabling Height changes the final Normal shader branch
            // even where the height derivative is zero. Preserve exact canonical
            // floats by replacing the entire Normal plane across that transition.
            dirty.tiles[Channel::Normal as usize].fill(true);
        }
        if changed.is_empty() {
            return Ok(dirty);
        }
        // Clones sample prior strokes at remote UVs. Static masks and groups
        // remain point-local, so a changed paint footprint still bounds them.
        for layer in set.layers.iter().chain(&previous.layers) {
            check_cancel(cancel)?;
            if let MaterialOperation::Paint { strokes, .. } = &layer.operation {
                for stroke in strokes {
                    check_cancel(cancel)?;
                    if stroke.mode == PaintMode::Clone {
                        return Ok(Self::full(resolution));
                    }
                }
            }
        }
        for stroke in changed {
            if let Err(error) = dirty.stroke(new, set.material, stroke, cancel) {
                if error == "Asset evaluation cancelled" {
                    return Err(error);
                }
                return Ok(Self::full(resolution));
            }
        }
        check_cancel(cancel)?;
        Ok(dirty)
    }
}

/// The final Normal pass's authored Height requirement, matching the compiled
/// program before pipeline-key normalization. Inputs are validated by callers.
/// Opacity, masks and group output channels do not prune compiled descendants or
/// their strokes; only disabled layers/ancestors remove them from the program.
pub(super) fn requires_height(set: &TextureSet, cancel: &dyn Fn() -> bool) -> Result<bool, String> {
    check_cancel(cancel)?;
    let mut children: BTreeMap<Option<u64>, Vec<&MaterialLayer>> = BTreeMap::new();
    for layer in &set.layers {
        check_cancel(cancel)?;
        if layer.enabled {
            children.entry(layer.parent).or_default().push(layer);
        }
    }
    let mut pending = vec![None];
    while let Some(parent) = pending.pop() {
        check_cancel(cancel)?;
        let Some(layers) = children.remove(&parent) else {
            continue;
        };
        for layer in layers {
            check_cancel(cancel)?;
            if let Some(height) = layer.channels.get(&Channel::Height) {
                if layer.effects.iter().any(|effect| {
                    effect.enabled
                        && effect.opacity > 0.
                        && effect.channels.contains(&Channel::Height)
                }) {
                    return Ok(true);
                }
                match &layer.operation {
                    MaterialOperation::Fill if height[0] != 0. => return Ok(true),
                    MaterialOperation::Projection { images, .. }
                        if images.contains_key(&Channel::Height) =>
                    {
                        return Ok(true);
                    }
                    MaterialOperation::Paint {
                        base: Some(base), ..
                    } if base.images.contains_key(&Channel::Height) => return Ok(true),
                    _ => {}
                }
            }
            let content = match &layer.operation {
                MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
                _ => &[],
            };
            for stroke in layer.mask.strokes.iter().chain(content) {
                check_cancel(cancel)?;
                if stroke.mode.samples_material()
                    && stroke.brush.channels.contains_key(&Channel::Height)
                    && !(stroke.mode == PaintMode::Smudge
                        && stroke
                            .sampling
                            .as_ref()
                            .is_some_and(|s| s.settings.smudge_pull == 0.))
                    && stroke
                        .sampling
                        .as_ref()
                        .and_then(|s| s.capture.as_ref())
                        .is_some_and(|c| c.images.contains_key(&Channel::Height))
                {
                    return Ok(true);
                }
                if stroke.mode == PaintMode::Paint
                    && stroke
                        .projector
                        .as_ref()
                        .is_some_and(|p| p.settings.images.contains_key(&Channel::Height))
                {
                    return Ok(true);
                }
                if stroke
                    .brush
                    .channels
                    .get(&Channel::Height)
                    .is_some_and(|height| height[0] != 0.)
                {
                    return Ok(true);
                }
            }
            if matches!(layer.operation, MaterialOperation::Group) {
                pending.push(Some(layer.id));
            }
        }
    }
    check_cancel(cancel)?;
    Ok(false)
}

// Bound cancellation latency without copying authored buffers. Byte payloads
// use larger chunks than structured points/vertices to preserve bulk comparison.
const COMPARE_ITEMS: usize = 256;
const COMPARE_BYTES: usize = 64 * 1024;

pub(super) fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Asset evaluation cancelled".into())
    } else {
        Ok(())
    }
}

fn same_slice<T: PartialEq>(
    a: &[T],
    b: &[T],
    batch: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    check_cancel(cancel)?;
    if a.len() != b.len() {
        return Ok(false);
    }
    if std::ptr::eq(a, b) {
        return Ok(true);
    }
    for (a, b) in a.chunks(batch).zip(b.chunks(batch)) {
        check_cancel(cancel)?;
        if a != b {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_mesh(
    a: &Arc<mesh::MeshAsset>,
    b: &Arc<mesh::MeshAsset>,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    check_cancel(cancel)?;
    if Arc::ptr_eq(a, b) {
        return Ok(true);
    }
    for (a, b) in [(&a.name, &b.name), (&a.sha256, &b.sha256)] {
        if !same_slice(a.as_bytes(), b.as_bytes(), COMPARE_BYTES, cancel)? {
            return Ok(false);
        }
    }
    for (a, b) in [(&a.materials, &b.materials), (&a.parts, &b.parts)] {
        if a.len() != b.len() {
            return Ok(false);
        }
        for (a, b) in a.iter().zip(b) {
            if !same_slice(a.as_bytes(), b.as_bytes(), COMPARE_BYTES, cancel)? {
                return Ok(false);
            }
        }
    }
    match (&a.source_topology, &b.source_topology) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            if !Arc::ptr_eq(a, b) {
                if a.faces.len() != b.faces.len() {
                    return Ok(false);
                }
                for (a, b) in a.faces.iter().zip(&b.faces) {
                    check_cancel(cancel)?;
                    if a.part != b.part
                        || a.triangles != b.triangles
                        || !same_slice(&a.vertices, &b.vertices, COMPARE_ITEMS, cancel)?
                    {
                        return Ok(false);
                    }
                }
            }
        }
        _ => return Ok(false),
    }
    Ok(same_slice(&a.vertices, &b.vertices, COMPARE_ITEMS, cancel)?
        && same_slice(&a.triangles, &b.triangles, COMPARE_ITEMS, cancel)?)
}

fn same_resources(
    old: &AssetProject,
    new: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if old.resources.len() != new.resources.len() {
        return Ok(false);
    }
    for (key, resource) in &old.resources {
        check_cancel(cancel)?;
        let Some(other) = new.resources.get(key) else {
            return Ok(false);
        };
        if !Arc::ptr_eq(resource, other)
            && !Arc::ptr_eq(&resource.bytes, &other.bytes)
            && !same_slice(&resource.bytes, &other.bytes, COMPARE_BYTES, cancel)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_selections(
    old: &AssetProject,
    new: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if old.selections.len() != new.selections.len() {
        return Ok(false);
    }
    for (a, b) in old.selections.iter().zip(&new.selections) {
        check_cancel(cancel)?;
        if a.id != b.id
            || !same_slice(
                a.mesh_hash.as_bytes(),
                b.mesh_hash.as_bytes(),
                COMPARE_BYTES,
                cancel,
            )?
            || !same_slice(&a.triangles, &b.triangles, COMPARE_ITEMS, cancel)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_layer_settings(
    a: &MaterialLayer,
    b: &MaterialLayer,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if a.id != b.id
        || a.parent != b.parent
        || a.opacity != b.opacity
        || a.blend != b.blend
        || a.channel_mixing != b.channel_mixing
        || a.channels != b.channels
        || a.effects != b.effects
        || a.mask.effects != b.mask.effects
        || a.mask.selection != b.mask.selection
        || a.mask.image != b.mask.image
        || a.mask.inverted != b.mask.inverted
        || !same_strokes(&a.mask.strokes, &b.mask.strokes, cancel)?
    {
        return Ok(false);
    }
    // Paint contents are compared separately for localized invalidation. All
    // remaining variants contain only fixed-size fields and channel maps.
    Ok(match (&a.operation, &b.operation) {
        (
            MaterialOperation::Paint { base: left, .. },
            MaterialOperation::Paint { base: right, .. },
        ) => left == right,
        _ => a.operation == b.operation,
    })
}

fn same_strokes(a: &[Stroke], b: &[Stroke], cancel: &dyn Fn() -> bool) -> Result<bool, String> {
    if a.len() != b.len() {
        return Ok(false);
    }
    for (a, b) in a.iter().zip(b) {
        check_cancel(cancel)?;
        if !same_stroke(a, b, cancel)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Full authored equality for worker-side candidate/history decisions.
/// Incremental rendering intentionally ignores names; authoring must retain them.
pub(crate) fn same_authored_project(
    a: &AssetProject,
    b: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if !same_mesh(&a.mesh, &b.mesh, cancel)?
        || a.texture_sets.len() != b.texture_sets.len()
        || !same_selections(a, b, cancel)?
        || !same_resources(a, b, cancel)?
        || !crate::asset::resources::same_sources(a, b, cancel)?
    {
        return Ok(false);
    }
    for (left, right) in a.selections.iter().zip(&b.selections) {
        check_cancel(cancel)?;
        if left.name != right.name {
            return Ok(false);
        }
    }
    for (key, left) in &a.resources {
        check_cancel(cancel)?;
        let Some(right) = b.resources.get(key) else {
            return Ok(false);
        };
        if left.name != right.name
            || left.sha256 != right.sha256
            || left.provenance != right.provenance
        {
            return Ok(false);
        }
    }
    for (left, right) in a.texture_sets.iter().zip(&b.texture_sets) {
        check_cancel(cancel)?;
        if left.id != right.id
            || left.name != right.name
            || left.material != right.material
            || left.resolution != right.resolution
            || left.layers.len() != right.layers.len()
        {
            return Ok(false);
        }
        for (left, right) in left.layers.iter().zip(&right.layers) {
            if left.name != right.name
                || left.enabled != right.enabled
                || !same_layer_settings(left, right, cancel)?
            {
                return Ok(false);
            }
            if let (
                MaterialOperation::Paint { strokes: left, .. },
                MaterialOperation::Paint { strokes: right, .. },
            ) = (&left.operation, &right.operation)
                && !same_strokes(left, right, cancel)?
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn same_stroke(a: &Stroke, b: &Stroke, cancel: &dyn Fn() -> bool) -> Result<bool, String> {
    check_cancel(cancel)?;
    if std::ptr::eq(a, b) {
        return Ok(true);
    }
    let same_protection = match (&a.protection, &b.protection) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.mesh_hash == b.mesh_hash
                && a.image == b.image
                && a.inverted == b.inverted
                && a.excluded_parts == b.excluded_parts
                && same_slice(&a.excluded_faces, &b.excluded_faces, COMPARE_ITEMS, cancel)?
                && match (&a.triangles, &b.triangles) {
                    (None, None) => true,
                    (Some(a), Some(b)) => same_slice(a, b, COMPARE_ITEMS, cancel)?,
                    _ => false,
                }
        }
        _ => false,
    };
    if a.evaluator_version != b.evaluator_version
        || !same_protection
        || a.projector != b.projector
        || a.sampling != b.sampling
        || a.particles != b.particles
        || a.reference_resolution != b.reference_resolution
        || a.mode != b.mode
        || a.brush != b.brush
        || a.clone_offset != b.clone_offset
    {
        return Ok(false);
    }
    match (&a.path, &b.path) {
        (StrokePath::UvStabilized(a), StrokePath::UvStabilized(b)) => Ok(a.settings == b.settings
            && same_slice(&a.input, &b.input, COMPARE_ITEMS, cancel)?
            && same_slice(&a.dabs, &b.dabs, COMPARE_ITEMS, cancel)?),
        (StrokePath::SurfaceStabilized(a), StrokePath::SurfaceStabilized(b)) => Ok(a.settings
            == b.settings
            && a.view == b.view
            && a.footprint == b.footprint
            && a.spacing_pixels == b.spacing_pixels
            && same_slice(
                a.mesh_hash.as_bytes(),
                b.mesh_hash.as_bytes(),
                COMPARE_BYTES,
                cancel,
            )?
            && same_slice(&a.input, &b.input, COMPARE_ITEMS, cancel)?
            && same_slice(&a.dabs, &b.dabs, COMPARE_ITEMS, cancel)?),
        (StrokePath::Uv { points: a }, StrokePath::Uv { points: b }) => {
            same_slice(a, b, COMPARE_ITEMS, cancel)
        }
        (StrokePath::UvPolygon { points: a }, StrokePath::UvPolygon { points: b }) => {
            same_slice(a, b, COMPARE_ITEMS, cancel)
        }
        (
            StrokePath::Surface {
                mesh_hash: a_hash,
                points: a,
                radius_world: a_radius,
            },
            StrokePath::Surface {
                mesh_hash: b_hash,
                points: b,
                radius_world: b_radius,
            },
        ) => Ok(a_radius == b_radius
            && same_slice(a_hash.as_bytes(), b_hash.as_bytes(), COMPARE_BYTES, cancel)?
            && same_slice(a, b, COMPARE_ITEMS, cancel)?),
        (StrokePath::SurfaceBrushFrame(a), StrokePath::SurfaceBrushFrame(b)) => Ok(a.reach
            == b.reach
            && a.alignment == b.alignment
            && a.sizing == b.sizing
            && a.view == b.view
            && same_slice(
                a.mesh_hash.as_bytes(),
                b.mesh_hash.as_bytes(),
                COMPARE_BYTES,
                cancel,
            )?
            && same_slice(&a.points, &b.points, COMPARE_ITEMS, cancel)?),
        (StrokePath::SurfaceBrush(a), StrokePath::SurfaceBrush(b)) => Ok(a.radius_world
            == b.radius_world
            && a.reach == b.reach
            && same_slice(
                a.mesh_hash.as_bytes(),
                b.mesh_hash.as_bytes(),
                COMPARE_BYTES,
                cancel,
            )?
            && same_slice(&a.points, &b.points, COMPARE_ITEMS, cancel)?),
        _ => Ok(false),
    }
}
