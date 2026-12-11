//! Authored image dependencies and optional external-source descriptions.
//! Embedded resources remain the authority for replay, regardless of source state.
use super::{AssetProject, Channel, MaterialLayer, MaterialOperation, Stroke};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResourceSource {
    Workspace {
        path: String,
    },
    Library {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<String>,
    },
}
impl ResourceSource {
    pub fn validate(&self) -> Result<(), String> {
        let bounded = |text: &str| !text.is_empty() && text.len() <= 4096 && !text.contains('\0');
        match self {
            Self::Workspace { path } => {
                if !bounded(path)
                    || path.contains(':')
                    || path
                        .split(['/', '\\'])
                        .any(|part| part.is_empty() || matches!(part, "." | ".."))
                {
                    return Err(
                        "Tracked image source must be a relative workspace file without traversal"
                            .into(),
                    );
                }
            }
            Self::Library { id, root } => {
                if !bounded(id) || root.as_ref().is_some_and(|path| !bounded(path)) {
                    return Err(
                        "Tracked library source needs a bounded qualified ID and optional root"
                            .into(),
                    );
                }
            }
        }
        Ok(())
    }
    pub fn identity(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(self).expect("ResourceSource contains only strings"))
        )
    }
    pub(crate) fn heap_bytes(&self) -> usize {
        match self {
            Self::Workspace { path } => path.capacity(),
            Self::Library { id, root } => id.capacity() + root.as_ref().map_or(0, String::capacity),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImageTarget {
    ContentEffect {
        effect_id: u64,
    },
    MaskEffect {
        effect_id: u64,
    },
    Projection {
        channel: Channel,
    },
    PaintBase {
        channel: Channel,
    },
    MaskImage,
    StrokeProtection {
        mask: bool,
        stroke: usize,
    },
    StrokeAlpha {
        mask: bool,
        stroke: usize,
    },
    StrokeProjection {
        mask: bool,
        stroke: usize,
        channel: Channel,
    },
    StrokeStencil {
        mask: bool,
        stroke: usize,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ImageUse {
    pub texture_set_id: u64,
    pub layer_id: u64,
    pub target: ImageTarget,
    #[serde(skip)]
    set_index: usize,
    #[serde(skip)]
    layer_index: usize,
}
impl ImageUse {
    fn binding<'a>(&self, project: &'a mut AssetProject) -> Result<&'a mut String, String> {
        let layer = project
            .texture_sets
            .get_mut(self.set_index)
            .filter(|set| set.id == self.texture_set_id)
            .ok_or("Resource use texture set changed")?
            .layers
            .get_mut(self.layer_index)
            .filter(|layer| layer.id == self.layer_id)
            .ok_or("Resource use layer changed")?;
        match self.target {
            ImageTarget::ContentEffect { effect_id } => {
                match &mut layer
                    .effects
                    .iter_mut()
                    .find(|effect| effect.id == effect_id)
                    .ok_or("Resource use content effect changed")?
                    .operation
                {
                    super::effects::EffectOperation::Warp {
                        image: Some(image), ..
                    } => Ok(image),
                    _ => Err("Resource use warp source changed".into()),
                }
            }
            ImageTarget::MaskEffect { effect_id } => {
                match &mut layer
                    .mask
                    .effects
                    .iter_mut()
                    .find(|effect| effect.id == effect_id)
                    .ok_or("Resource use mask effect changed")?
                    .operation
                {
                    super::effects::EffectOperation::Combine {
                        source: super::effects::MaskSource::Image { image },
                        ..
                    } => Ok(image),
                    _ => Err("Resource use mask source changed".into()),
                }
            }
            ImageTarget::Projection { channel } => {
                let MaterialOperation::Projection { images, .. } = &mut layer.operation else {
                    return Err("Resource use operation changed".into());
                };
                images
                    .get_mut(&channel)
                    .ok_or_else(|| "Resource use projection changed".into())
            }
            ImageTarget::PaintBase { .. } => {
                Err("Converted Paint pixels are immutable inputs".into())
            }
            ImageTarget::MaskImage => layer
                .mask
                .image
                .as_mut()
                .ok_or_else(|| "Resource use mask changed".into()),
            ImageTarget::StrokeAlpha { mask, stroke } => Self::stroke(layer, mask, stroke)?
                .brush
                .alpha
                .as_mut()
                .ok_or_else(|| "Resource use alpha changed".into()),
            ImageTarget::StrokeProtection { mask, stroke } => Self::stroke(layer, mask, stroke)?
                .protection
                .as_mut()
                .and_then(|p| p.image.as_mut())
                .ok_or_else(|| "Resource use protection changed".into()),
            ImageTarget::StrokeProjection {
                mask,
                stroke,
                channel,
            } => Self::stroke(layer, mask, stroke)?
                .projector
                .as_mut()
                .ok_or("Resource use projector changed")?
                .settings
                .images
                .get_mut(&channel)
                .ok_or_else(|| "Resource use projection channel changed".into()),
            ImageTarget::StrokeStencil { mask, stroke } => {
                Ok(&mut Self::stroke(layer, mask, stroke)?
                    .projector
                    .as_mut()
                    .ok_or("Resource use projector changed")?
                    .settings
                    .stencil
                    .as_mut()
                    .ok_or("Resource use stencil changed")?
                    .image)
            }
        }
    }
    fn stroke(layer: &mut MaterialLayer, mask: bool, index: usize) -> Result<&mut Stroke, String> {
        let strokes = if mask {
            &mut layer.mask.strokes
        } else {
            let MaterialOperation::Paint { strokes, .. } = &mut layer.operation else {
                return Err("Resource use paint layer changed".into());
            };
            strokes
        };
        strokes
            .get_mut(index)
            .ok_or_else(|| "Resource use stroke changed".into())
    }
}

fn visit_images(
    project: &AssetProject,
    cancel: &dyn Fn() -> bool,
    mut visit: impl FnMut(&str, ImageUse) -> Result<(), String>,
) -> Result<(), String> {
    for (set_index, set) in project.texture_sets.iter().enumerate() {
        for (layer_index, layer) in set.layers.iter().enumerate() {
            let mut emit = |key: &str, target| {
                if cancel() {
                    return Err("Resource inspection cancelled".into());
                }
                visit(
                    key,
                    ImageUse {
                        texture_set_id: set.id,
                        layer_id: layer.id,
                        target,
                        set_index,
                        layer_index,
                    },
                )
            };
            if let Some(key) = &layer.mask.image {
                emit(key, ImageTarget::MaskImage)?;
            }
            for effect in &layer.mask.effects {
                if let super::effects::EffectOperation::Combine {
                    source: super::effects::MaskSource::Image { image },
                    ..
                } = &effect.operation
                {
                    emit(
                        image,
                        ImageTarget::MaskEffect {
                            effect_id: effect.id,
                        },
                    )?;
                }
            }
            for effect in &layer.effects {
                if let super::effects::EffectOperation::Warp {
                    image: Some(image), ..
                } = &effect.operation
                {
                    emit(
                        image,
                        ImageTarget::ContentEffect {
                            effect_id: effect.id,
                        },
                    )?;
                }
            }
            if let MaterialOperation::Projection { images, .. } = &layer.operation {
                for (channel, key) in images {
                    emit(key, ImageTarget::Projection { channel: *channel })?;
                }
            }
            if let MaterialOperation::Paint { base: Some(base), .. } = &layer.operation {
                for (channel, key) in &base.images {
                    emit(key, ImageTarget::PaintBase { channel: *channel })?;
                }
            }
            let content = match &layer.operation {
                MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
                _ => &[],
            };
            for (mask, strokes) in [(false, content), (true, layer.mask.strokes.as_slice())] {
                for (index, stroke) in strokes.iter().enumerate() {
                    if cancel() {
                        return Err("Resource inspection cancelled".into());
                    }
                    if let Some(key) = &stroke.brush.alpha {
                        emit(
                            key,
                            ImageTarget::StrokeAlpha {
                                mask,
                                stroke: index,
                            },
                        )?;
                    }
                    if let Some(key) = stroke.protection.as_ref().and_then(|p| p.image.as_ref()) {
                        emit(
                            key,
                            ImageTarget::StrokeProtection {
                                mask,
                                stroke: index,
                            },
                        )?;
                    }
                    if let Some(projector) = &stroke.projector {
                        for (channel, key) in &projector.settings.images {
                            emit(
                                key,
                                ImageTarget::StrokeProjection {
                                    mask,
                                    stroke: index,
                                    channel: *channel,
                                },
                            )?;
                        }
                        if let Some(stencil) = &projector.settings.stencil {
                            emit(
                                &stencil.image,
                                ImageTarget::StrokeStencil {
                                    mask,
                                    stroke: index,
                                },
                            )?;
                        }
                    }
                }
            }
        }
    }
    if cancel() {
        return Err("Resource inspection cancelled".into());
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct ImageUsePage {
    pub total_uses: usize,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub uses: Vec<ImageUse>,
}

#[derive(Debug, Serialize)]
pub struct ImageSummary {
    pub resource: String,
    /// A bounded display label; resource identity always uses the full hash.
    pub name: String,
    pub byte_length: usize,
    pub uses: usize,
    pub tracked_sources: usize,
}

#[derive(Debug, Serialize)]
pub struct ImageInventory {
    pub total: usize,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub images: Vec<ImageSummary>,
}

pub fn image_inventory(
    project: &AssetProject,
    target: Option<(u64, u64)>,
    offset: usize,
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<ImageInventory, String> {
    if limit > 512 {
        return Err("Image inventory page limit exceeds 512".into());
    }
    if let Some((set, layer)) = target {
        project.layer(set, layer)?;
    }
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    visit_images(project, cancel, |key, usage| {
        if target.is_none_or(|(set, layer)| usage.texture_set_id == set && usage.layer_id == layer)
        {
            *counts.entry(key.into()).or_default() += 1;
        }
        Ok(())
    })?;
    let mut total = 0usize;
    let mut images = Vec::new();
    images
        .try_reserve_exact(limit)
        .map_err(|_| "Image inventory allocation failed")?;
    for (key, resource) in &project.resources {
        if cancel() {
            return Err("Image inventory cancelled".into());
        }
        if resource.bytes.starts_with(super::sampling::MAGIC)
            || super::mesh_maps::is_blob(&resource.bytes)
            || (target.is_some() && !counts.contains_key(key))
        {
            continue;
        }
        if total >= offset && images.len() < limit {
            images.push(ImageSummary {
                resource: key.clone(),
                name: resource.name.chars().take(256).collect(),
                byte_length: resource.bytes.len(),
                uses: counts.get(key).copied().unwrap_or(0),
                tracked_sources: project.resource_sources.get(key).map_or(0, Vec::len),
            });
        }
        total = total
            .checked_add(1)
            .ok_or("Image inventory count overflow")?;
    }
    let end = offset.saturating_add(images.len());
    Ok(ImageInventory {
        total,
        offset,
        next_offset: (limit > 0 && end < total).then_some(end),
        images,
    })
}
pub fn image_uses(
    project: &AssetProject,
    resource: &str,
    offset: usize,
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<ImageUsePage, String> {
    if !project.resources.contains_key(resource) {
        return Err("Unknown image resource".into());
    }
    if limit > 512 {
        return Err("Image-use page limit exceeds 512".into());
    }
    let mut total = 0usize;
    let mut uses = Vec::new();
    uses.try_reserve_exact(limit)
        .map_err(|_| "Image-use page allocation failed")?;
    visit_images(project, cancel, |key, usage| {
        if key == resource {
            if total >= offset && uses.len() < limit {
                uses.push(usage);
            }
            total = total.checked_add(1).ok_or("Image-use count overflow")?;
        }
        Ok(())
    })?;
    let end = offset.saturating_add(uses.len());
    Ok(ImageUsePage {
        total_uses: total,
        offset,
        next_offset: (limit > 0 && end < total).then_some(end),
        uses,
    })
}

#[derive(Debug)]
pub struct ImageReplacement {
    pub replaced_uses: usize,
    pub project: Option<AssetProject>,
}
pub fn replacement_candidate(
    project: &AssetProject,
    old: &str,
    new: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<ImageReplacement, String> {
    for key in [old, new] {
        if cancel() {
            return Err("Image replacement cancelled".into());
        }
        let resource = project
            .resources
            .get(key)
            .ok_or("Unknown replacement image resource")?;
        if resource.bytes.starts_with(super::sampling::MAGIC)
            || super::mesh_maps::is_blob(&resource.bytes)
        {
            return Err("Captured material samples are immutable; choose an image resource".into());
        }
        if resource.sha256 != key
            || format!("{:x}", Sha256::digest(resource.bytes.as_slice())) != key
        {
            return Err("Replacement image identity does not match its embedded bytes".into());
        }
        crate::pixels::Pixels::decode(&resource.bytes)?;
    }
    if old == new {
        return Ok(ImageReplacement {
            replaced_uses: 0,
            project: None,
        });
    }
    let mut candidate = None;
    let mut count = 0;
    visit_images(project, cancel, |key, usage| {
        if key == old && !matches!(usage.target, ImageTarget::PaintBase { .. }) {
            *usage.binding(candidate.get_or_insert_with(|| project.clone()))? = new.into();
            count += 1;
        }
        Ok(())
    })?;
    Ok(ImageReplacement {
        replaced_uses: count,
        project: candidate,
    })
}

pub(crate) fn same_sources(
    a: &AssetProject,
    b: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<bool, String> {
    if a.resource_sources.len() != b.resource_sources.len() {
        return Ok(false);
    }
    for ((left_key, left), (right_key, right)) in a.resource_sources.iter().zip(&b.resource_sources)
    {
        if cancel() {
            return Err("Resource source comparison cancelled".into());
        }
        if left_key != right_key || left.len() != right.len() {
            return Ok(false);
        }
        for (left, right) in left.iter().zip(right) {
            if cancel() {
                return Err("Resource source comparison cancelled".into());
            }
            if left != right {
                return Ok(false);
            }
        }
    }
    if cancel() {
        return Err("Resource source comparison cancelled".into());
    }
    Ok(true)
}

pub(crate) fn source_heap_bytes(
    project: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    let mut bytes = super::stabilization::control::json::tree_storage::<String, Vec<ResourceSource>>(
        project.resource_sources.len(),
    );
    for (key, sources) in &project.resource_sources {
        if cancel() {
            return Err("Resource source accounting cancelled".into());
        }
        bytes = bytes.saturating_add(key.capacity()).saturating_add(
            sources
                .capacity()
                .saturating_mul(std::mem::size_of::<ResourceSource>()),
        );
        for source in sources {
            bytes = bytes.saturating_add(source.heap_bytes());
        }
    }
    Ok(bytes)
}

pub(crate) fn validate_sources(
    project: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    if project.resource_sources.len() > project.resources.len() {
        return Err("Tracked sources exceed the resource catalog".into());
    }
    for (key, sources) in &project.resource_sources {
        if cancel() {
            return Err("Resource source validation cancelled".into());
        }
        let resource = project
            .resources
            .get(key)
            .ok_or("Tracked source refers to an unknown resource")?;
        if resource.bytes.starts_with(super::sampling::MAGIC)
            || super::mesh_maps::is_blob(&resource.bytes)
        {
            return Err("Captured material samples cannot track external image sources".into());
        }
        if sources.is_empty() || sources.len() > 16 {
            return Err("A resource needs 1–16 tracked sources".into());
        }
        let mut unique = std::collections::BTreeSet::new();
        for source in sources {
            source.validate()?;
            if !unique.insert(source.identity()) {
                return Err("Duplicate tracked image source".into());
            }
        }
    }
    Ok(())
}
