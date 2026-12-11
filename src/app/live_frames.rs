//! Captures immutable material inputs on the editor thread. Rendering and encoding
//! happen on the live link's worker, independently of Blender's polling rate.
use super::{Workbench, asset_ui::live_paint::LivePaint};
use crate::{
    asset::{
        AssetProject, Channel,
        evaluator::{EvaluatedSet, GpuEvaluator, incremental::PreviewCache},
        export::template::{OutputTemplate, SourceSampler},
    },
    gpu::GpuContext,
    pixels::Pixels,
};
use std::sync::Arc;

pub(super) const MAX_FRAME_BYTES: usize = 768 * 1024 * 1024;
const PREVIEW_SIDE: u32 = 256;

pub(super) struct LiveMap {
    pub set_id: u64,
    pub channel: String,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub encoding: &'static str,
    pub height_range_metres: Option<[f32; 2]>,
}

pub(super) enum LiveSource {
    Image {
        pixels: Arc<Pixels>,
        preview: bool,
        trace: FrameTrace,
    },
    Asset {
        project: Arc<AssetProject>,
        gpu: GpuContext,
        paint: Option<LivePaint>,
        preview: bool,
        brush_target: Option<(u64, bool)>,
        trace: FrameTrace,
    },
}

pub(super) struct FrameTrace(Option<(std::time::Instant, u64, bool, bool)>);

impl FrameTrace {
    fn capture(revision: u64, preview: bool, gesture: bool) -> Self {
        let trace = Self(
            std::env::var_os("TEXTURE_WORKSHOP_PERF_TRACE")
                .map(|_| (std::time::Instant::now(), revision, preview, gesture)),
        );
        trace.stage("capture");
        trace
    }
    fn stage(&self, stage: &str) {
        if let Some((start, revision, preview, gesture)) = self.0 {
            let utc = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            eprintln!(
                "TW_LIVE {}",
                serde_json::json!({"stage":stage,"time":utc,"revision":revision,
                "preview":preview,"gesture":gesture,"milliseconds":start.elapsed().as_secs_f64()*1000.})
            );
        }
    }
}

#[derive(Default)]
pub(super) struct LiveEvaluator {
    gpu: Option<(wgpu::Device, GpuEvaluator)>,
    preview: PreviewCache,
}

impl Workbench {
    pub(super) fn capture_live_source(&self, preview: bool) -> Result<LiveSource, String> {
        if let Some(project) = &self.session.document.asset {
            let paint = self.live_paint();
            return Ok(LiveSource::Asset {
                trace: FrameTrace::capture(self.revision, preview, paint.is_some()),
                project: project.clone(),
                gpu: self
                    .session
                    .gpu
                    .clone()
                    .ok_or("Asset live link needs a GPU")?,
                // A held gesture can refine while the pen is still down. Both
                // resolutions evaluate the same temporary paint/property state.
                paint,
                preview,
                brush_target: self.live_brush_target(),
            });
        }
        // In particular, do not rerun trusted Python effects or substitute the
        // displayed diagnostic, mip, channel inspection, or selected layer here.
        if !self.render_ready() {
            return Err(self
                .error
                .clone()
                .unwrap_or_else(|| "Image evaluation pending".into()));
        }
        let result = self.evaluation.as_ref().ok_or("Image evaluation pending")?;
        Ok(LiveSource::Image {
            pixels: result.output.clone(),
            preview,
            trace: FrameTrace::capture(self.revision, preview, false),
        })
    }
}

impl LiveSource {
    pub(super) fn image_drag(pixels: Arc<Pixels>, revision: u64) -> Self {
        Self::Image {
            pixels,
            preview: true,
            trace: FrameTrace::capture(revision, true, true),
        }
    }

    pub(super) fn render(
        self,
        renderer: &mut LiveEvaluator,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<LiveMap>, String> {
        check_cancel(cancelled)?;
        match self {
            Self::Image {
                pixels,
                preview,
                trace,
            } => {
                let frame = image_map(&pixels, preview, cancelled)?;
                trace.stage("encoded");
                Ok(vec![frame])
            }
            Self::Asset {
                mut project,
                gpu,
                paint,
                preview,
                brush_target,
                trace,
            } => {
                check_frame_size(
                    project
                        .texture_sets
                        .iter()
                        .map(|s| size(s.resolution, preview)),
                )?;
                if let Some(paint) = paint {
                    paint.apply(Arc::make_mut(&mut project), cancelled)?;
                }
                trace.stage("intent_ready");
                if renderer
                    .gpu
                    .as_ref()
                    .is_none_or(|(device, _)| *device != gpu.device)
                {
                    renderer.preview = PreviewCache::default();
                    renderer.gpu = Some((gpu.device.clone(), GpuEvaluator::new(gpu)?));
                }
                let (_, evaluator) = renderer
                    .gpu
                    .as_mut()
                    .expect("initialized live GPU evaluator");
                let mut maps = Vec::new();
                if preview {
                    // Layer/brush changes only invalidate affected sets, tiles and channels.
                    let sets =
                        renderer
                            .preview
                            .evaluate(evaluator, project, PREVIEW_SIDE, cancelled)?;
                    trace.stage("evaluated");
                    for set in sets.values() {
                        append_material_maps(set, cancelled, &mut maps)?;
                    }
                } else {
                    // Release full-precision float maps after encoding each set.
                    for set in &project.texture_sets {
                        let evaluated =
                            evaluator.evaluate_set(&project, set.id, set.resolution, cancelled)?;
                        trace.stage("evaluated_set");
                        append_material_maps(&evaluated, cancelled, &mut maps)?;
                        if let Some((set_id, surface)) = brush_target
                            && set.id == set_id
                        {
                            evaluator.warm_live_brush(surface, cancelled);
                            trace.stage("brush_warm");
                        }
                    }
                }
                trace.stage("encoded");
                Ok(maps)
            }
        }
    }
}

fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("Live preview superseded".into())
    } else {
        Ok(())
    }
}

fn size([w, h]: [u32; 2], preview: bool) -> [u32; 2] {
    if preview {
        crate::preview::bounded_dimensions_with_limit(w as usize, h as usize, PREVIEW_SIDE as usize)
            .map(|n| n as u32)
    } else {
        [w, h]
    }
}

fn check_frame_size(sizes: impl Iterator<Item = [u32; 2]>) -> Result<(), String> {
    // All eight material channels are RGBA on the wire. Height has 16-bit
    // samples and the other seven channels follow the standard 8-bit export.
    let bytes_per_pixel = 4 * (Channel::ALL.len() as u64 + 1);
    let bytes: u64 = sizes
        .map(|[w, h]| u64::from(w) * u64::from(h) * bytes_per_pixel)
        .sum();
    if bytes > MAX_FRAME_BYTES as u64 {
        return Err("Live material exceeds the 768 MiB frame limit. Reduce texture-set sizes for full detail.".into());
    }
    Ok(())
}

fn quantize8(value: f32) -> u8 {
    (value.clamp(0., 1.) * 255.).round() as u8
}

fn store_sample(bytes: &mut Vec<u8>, rgba: [f32; 4], wide: bool) {
    if wide {
        for v in rgba {
            bytes.extend_from_slice(&((v.clamp(0., 1.) * 65535.).round() as u16).to_le_bytes());
        }
    } else {
        bytes.extend_from_slice(&rgba.map(quantize8));
    }
}

fn buffer([w, h]: [u32; 2], wide: bool) -> Result<Vec<u8>, String> {
    let length = u64::from(w) * u64::from(h) * if wide { 8 } else { 4 };
    if length > MAX_FRAME_BYTES as u64 {
        return Err("Image exceeds the 768 MiB live frame limit".into());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length as usize)
        .map_err(|_| "Cannot allocate live texture pixels")?;
    Ok(bytes)
}

fn rgba(p: &[f32]) -> [f32; 4] {
    match p {
        [v] => [*v, *v, *v, 1.],
        [v, a] => [*v, *v, *v, *a],
        [r, g, b] => [*r, *g, *b, 1.],
        [r, g, b, a] => [*r, *g, *b, *a],
        _ => unreachable!("validated RGBA-compatible source"),
    }
}

fn image_map(
    image: &Pixels,
    preview: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<LiveMap, String> {
    if !(1..=4).contains(&image.channels) || image.width == 0 || image.height == 0 {
        return Err("Unsupported live image layout".into());
    }
    let resolution = size([image.width as u32, image.height as u32], preview);
    let [width, height] = resolution;
    let wide = !preview && image.bits == 16;
    let mut bytes = buffer(resolution, wide)?;
    // Centre sampling is fast and retains exact source texels. The complete
    // authored frame takes the identical path with a 1:1 source footprint.
    for y in 0..height as usize {
        check_cancel(cancelled)?;
        let sy = (2 * y + 1) * image.height / (2 * height as usize);
        for x in 0..width as usize {
            let sx = (2 * x + 1) * image.width / (2 * width as usize);
            store_sample(&mut bytes, rgba(image.pixel(sx, sy)), wide);
        }
    }
    Ok(LiveMap {
        set_id: 0,
        channel: "base_color".into(),
        width,
        height,
        bytes,
        encoding: if wide { "rgba16le_srgb" } else { "rgba8_srgb" },
        height_range_metres: None,
    })
}

fn append_material_maps(
    set: &EvaluatedSet,
    cancelled: &dyn Fn() -> bool,
    output: &mut Vec<LiveMap>,
) -> Result<(), String> {
    let [width, height] = set.resolution;
    let layout = OutputTemplate::default();
    for channel in Channel::ALL {
        let definition = layout
            .outputs
            .iter()
            .find(|d| d.id == channel.key())
            .ok_or("Missing standard material output")?;
        // Reuse export's alignment checks and physical height normalization.
        let sampler = SourceSampler::new(set, definition, cancelled)?;
        let wide = channel == Channel::Height;
        let mut bytes = buffer(set.resolution, wide)?;
        let values = &set.maps[&channel].data;
        let opacity = &set.maps[&Channel::Opacity].data;
        for (y, row) in values.chunks_exact(width as usize * 4).enumerate() {
            check_cancel(cancelled)?;
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                let index = y * width as usize + x;
                let rgba = match channel {
                    Channel::BaseColor => [pixel[0], pixel[1], pixel[2], opacity[index * 4]],
                    Channel::Normal | Channel::Emission => [pixel[0], pixel[1], pixel[2], 1.],
                    Channel::Height => {
                        let value = sampler.sample(index, 0)?;
                        [value, value, value, 1.]
                    }
                    _ => [pixel[0], pixel[0], pixel[0], 1.],
                };
                store_sample(&mut bytes, rgba, wide);
            }
        }
        let encoding = match channel {
            Channel::Height => "rgba16le_data",
            Channel::BaseColor | Channel::Emission => "rgba8_srgb",
            _ => "rgba8_data",
        };
        output.push(LiveMap {
            set_id: set.texture_set_id,
            channel: channel.key().into(),
            width,
            height,
            bytes,
            encoding,
            height_range_metres: sampler.height_range,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_material_frame_matches_exported_png_samples() {
        // Vary both axes, all source channels, alpha and signed physical height.
        let resolution = [11, 8];
        let mut maps = std::collections::BTreeMap::new();
        for (number, channel) in Channel::ALL.into_iter().enumerate() {
            let mut data = Vec::new();
            for i in 0..88 {
                let v = ((i * 5 + number * 19) % 91) as f32 / 90.;
                let r = if channel == Channel::Height {
                    v * 0.021 - 0.013
                } else {
                    v
                };
                data.extend_from_slice(&[r, 1. - v, v * 0.25, 0.73]);
            }
            maps.insert(channel, Arc::new(Pixels::new(11, 8, 4, data).unwrap()));
        }
        let set = EvaluatedSet {
            texture_set_id: 7,
            resolution,
            maps,
        };
        let export = crate::asset::export::encode_maps(&set, false).unwrap();
        let mut live = Vec::new();
        append_material_maps(&set, &|| false, &mut live).unwrap();
        assert_eq!(live.len(), Channel::ALL.len());
        for map in live {
            assert_eq!((map.width, map.height, map.set_id), (11, 8, 7));
            let png =
                image::load_from_memory(&export.files[&format!("{}.png", map.channel)]).unwrap();
            if map.channel == "height" {
                assert_eq!(
                    map.height_range_metres,
                    Some([export.height_min_metres, export.height_max_metres])
                );
                assert_eq!(map.encoding, "rgba16le_data");
                let expected: Vec<_> = png
                    .to_rgba16()
                    .into_raw()
                    .into_iter()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                assert_eq!(map.bytes, expected);
            } else {
                assert_eq!(map.bytes, png.to_rgba8().into_raw(), "{}", map.channel);
            }
        }
    }

    #[test]
    fn standalone_progressive_image_refines_without_losing_alpha_or_precision() {
        let mut pixels = Pixels::new(
            512,
            16,
            2,
            (0..8192)
                .flat_map(|i| [i as f32 / 8191., 1. - i as f32 / 8191.])
                .collect(),
        )
        .unwrap();
        pixels.bits = 16;
        let low = image_map(&pixels, true, &|| false).unwrap();
        assert_eq!(
            (low.width, low.height, low.encoding),
            (256, 8, "rgba8_srgb")
        );
        let full = image_map(&pixels, false, &|| false).unwrap();
        assert_eq!(
            (full.width, full.height, full.encoding),
            (512, 16, "rgba16le_srgb")
        );
        let expected: Vec<_> = image::load_from_memory(&pixels.png().unwrap())
            .unwrap()
            .to_rgba16()
            .into_raw()
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(full.bytes, expected);
        assert!(image_map(&pixels, true, &|| true).is_err());
    }

    #[test]
    fn full_material_budget_is_checked_across_texture_sets() {
        assert!(check_frame_size([[4096, 4096]].into_iter()).is_ok());
        assert!(check_frame_size([[4096, 4096]; 2].into_iter()).is_err());
        assert!(check_frame_size([[4096, 4096]; 2].into_iter().map(|r| size(r, true))).is_ok());
    }
}
