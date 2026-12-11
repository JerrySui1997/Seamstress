//! Shared scalar source sampling for raster packing and streamed PSD rows.
use super::*;

pub(crate) struct SourceSampler<'a> {
    set: &'a EvaluatedSet,
    pub definition: &'a OutputDefinition,
    pub height_range: Option<[f32; 2]>,
}

impl<'a> SourceSampler<'a> {
    pub fn new(
        set: &'a EvaluatedSet,
        definition: &'a OutputDefinition,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        definition.validate()?;
        super::super::super::validate_resolution(set.resolution)?;
        let [w, h] = set.resolution.map(|v| v as usize);
        for source in &definition.channels {
            let channel = match source {
                Component::Channel { channel, .. } => Some(*channel),
                Component::Height { .. } => Some(Channel::Height),
                _ => None,
            };
            if let Some(channel) = channel {
                let map = set
                    .maps
                    .get(&channel)
                    .ok_or("Output source channel is missing")?;
                if (map.width, map.height, map.channels, map.data.len()) != (w, h, 4, w * h * 4) {
                    return Err("Output source channels must be aligned RGBA maps".into());
                }
            }
        }
        let height_range = if definition.has_height() {
            let mut low = f32::INFINITY;
            let mut high = f32::NEG_INFINITY;
            for row in set.maps[&Channel::Height].data.chunks(w * 4) {
                if cancelled() {
                    return Err("Export cancelled".into());
                }
                for pixel in row.as_chunks::<4>().0 {
                    if !pixel[0].is_finite() {
                        return Err("Height output contains non-finite metres".into());
                    }
                    low = low.min(pixel[0]);
                    high = high.max(pixel[0]);
                }
            }
            if !(high - low).is_finite() {
                return Err("Height range cannot be normalized without overflow".into());
            }
            Some([low, high])
        } else {
            None
        };
        Ok(Self {
            set,
            definition,
            height_range,
        })
    }

    pub fn sample(&self, index: usize, component: usize) -> Result<f32, String> {
        let source = self
            .definition
            .channels
            .get(component)
            .ok_or("Output component is outside its layout")?;
        if index >= self.set.resolution[0] as usize * self.set.resolution[1] as usize {
            return Err("Output sample is outside the material map".into());
        }
        let (value, invert) = match source {
            Component::Constant { value } => (*value, false),
            Component::Channel {
                channel,
                component,
                invert,
            } => (
                self.set.maps[channel].data[index * 4 + *component as usize],
                *invert,
            ),
            Component::Height { invert } => {
                let [low, high] = self.height_range.ok_or("Missing physical height range")?;
                (
                    if high > low {
                        (self.set.maps[&Channel::Height].data[index * 4] - low) / (high - low)
                    } else {
                        0.
                    },
                    *invert,
                )
            }
        };
        if !value.is_finite() {
            return Err("Output source contains non-finite samples".into());
        }
        Ok(if invert { 1. - value } else { value })
    }

    pub fn normal_convention(&self) -> Option<&'static str> {
        (self.definition.semantic == OutputSemantic::Normal).then(|| {
            if matches!(
                self.definition.channels[1],
                Component::Channel { invert: true, .. }
            ) {
                "-Y"
            } else {
                "+Y"
            }
        })
    }
}

pub fn pack_output(
    set: &EvaluatedSet,
    definition: &OutputDefinition,
    bit_depth: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<PackedOutput, String> {
    super::super::validate_bit_depth(bit_depth)?;
    let source = SourceSampler::new(set, definition, cancelled)?;
    let [w, h] = set.resolution.map(|v| v as usize);
    let mut data = Vec::new();
    data.try_reserve_exact(w * h * definition.channels.len())
        .map_err(|_| "Cannot allocate export output")?;
    for y in 0..h {
        if cancelled() {
            return Err("Export cancelled".into());
        }
        for x in 0..w {
            for c in 0..definition.channels.len() {
                data.push(source.sample(y * w + x, c)?);
            }
        }
    }
    // Asset maps support 1-pixel axes, unlike the legacy tile-image constructor.
    // Dimensions, layout and source counts were validated above.
    let pixels = Pixels {
        width: w,
        height: h,
        channels: definition.channels.len(),
        data,
        bits: if definition.has_height() {
            16
        } else {
            definition.bit_depth.unwrap_or(bit_depth)
        },
    };
    Ok(PackedOutput {
        pixels,
        height_range: source.height_range,
        normal_convention: source.normal_convention(),
    })
}
