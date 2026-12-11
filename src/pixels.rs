use image::{DynamicImage, ImageBuffer, ImageFormat};
use serde::{Deserialize, Serialize};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapKind {
    Colour,
    Data,
    Normal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub bits: u8,
    pub data: Vec<f32>,
}

impl Pixels {
    pub fn wrap_gutter(&self, pixels: usize) -> Result<Self, String> {
        if pixels > self.width.min(self.height) {
            return Err("Gutter must not exceed the texture's smaller dimension".into());
        }
        if pixels == 0 {
            return Ok(self.clone());
        }
        let (width, height) = (self.width + pixels * 2, self.height + pixels * 2);
        if width * height > 40_000_000 {
            return Err("Gutter output exceeds 40 million pixels".into());
        }
        let mut data = Vec::with_capacity(width * height * self.channels);
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(self.pixel(
                    (x + self.width - pixels) % self.width,
                    (y + self.height - pixels) % self.height,
                ));
            }
        }
        let mut result = Self::new(width, height, self.channels, data)?;
        result.bits = self.bits;
        Ok(result)
    }
    pub fn mip(&self, level: usize, kind: MapKind) -> Result<Self, String> {
        self.mip_cancellable(level, kind, &|| false)
    }
    pub fn mip_cancellable(
        &self,
        level: usize,
        kind: MapKind,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        if cancelled() {
            return Err("Mip superseded".into());
        }
        if level > 16 || kind == MapKind::Normal && self.channels != 3 {
            return Err("Invalid mip level or normal-map channels".into());
        }
        let mut out = self.clone();
        for _ in 0..level {
            let mut work = Vec::with_capacity(out.data.len());
            for row in out.data.chunks_exact(out.width * out.channels) {
                if cancelled() {
                    return Err("Mip superseded".into());
                }
                for pixel in row.chunks_exact(out.channels) {
                    work.extend(encode_work(pixel, kind));
                }
            }
            let (width, height) = (
                ((out.width as f32 * 0.5).round() as usize).max(1),
                ((out.height as f32 * 0.5).round() as usize).max(1),
            );
            let mut data = Vec::with_capacity(width * height * out.channels);
            let sx = out.width as f32 / width as f32;
            let sy = out.height as f32 / height as f32;
            for y in 0..height {
                if cancelled() {
                    return Err("Mip superseded".into());
                }
                for x in 0..width {
                    let mut average = vec![0.; out.channels];
                    for dy in [-0.25, 0.25] {
                        for dx in [-0.25, 0.25] {
                            let px = (x as f32 + 0.5 + dx) * sx - 0.5;
                            let py = (y as f32 + 0.5 + dy) * sy - 0.5;
                            let sample = out.sample_periodic_work(px, py, &work);
                            for c in 0..out.channels {
                                average[c] += sample[c] * 0.25;
                            }
                        }
                    }
                    data.extend(decode_work(&average, kind));
                }
            }
            // Preview mips may be smaller than the 8px source-authoring minimum.
            out = Self {
                width,
                height,
                channels: out.channels,
                bits: out.bits,
                data,
            };
        }
        Ok(out)
    }
    fn sample_periodic_work(&self, x: f32, y: f32, work: &[f32]) -> Vec<f32> {
        let (ix, iy) = (x.floor() as isize, y.floor() as isize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let mut out = vec![0.; self.channels];
        for (dx, wx) in [(0, 1. - fx), (1, fx)] {
            for (dy, wy) in [(0, 1. - fy), (1, fy)] {
                let x = (ix + dx).rem_euclid(self.width as isize) as usize;
                let y = (iy + dy).rem_euclid(self.height as isize) as usize;
                let i = (y * self.width + x) * self.channels;
                let sample = &work[i..i + self.channels];
                for c in 0..self.channels {
                    out[c] += sample[c] * wx * wy;
                }
            }
        }
        out
    }
    pub fn new(
        width: usize,
        height: usize,
        channels: usize,
        data: Vec<f32>,
    ) -> Result<Self, String> {
        if width < 8
            || height < 8
            || width.checked_mul(height).is_none_or(|n| n > 40_000_000)
            || !(1..=4).contains(&channels)
        {
            return Err(
                "Image must be at least 8x8, at most 40 million pixels and have 1–4 channels"
                    .into(),
            );
        }
        if data.len() != width * height * channels || data.iter().any(|v| !v.is_finite()) {
            return Err("Invalid image storage or non-finite samples".into());
        }
        Ok(Self {
            width,
            height,
            channels,
            bits: 8,
            data,
        })
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
        if w < 8 || h < 8 || (w as u64) * (h as u64) > 40_000_000 {
            return Err("Invalid source dimensions; limit is 40 million pixels".into());
        }
        let decoded = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        let sample_bits = decoded.color().bits_per_pixel() / decoded.color().channel_count() as u16;
        if sample_bits > 16 {
            return Err(
                "Floating-point image inputs are not supported; use 8-bit or 16-bit PNG".into(),
            );
        }
        let bits = if sample_bits > 8 { 16 } else { 8 };
        let channels = decoded.color().channel_count() as usize;
        let normalized16 =
            |values: Vec<u16>| values.into_iter().map(|v| v as f32 / 65535.).collect();
        let data = match decoded {
            DynamicImage::ImageLuma16(im) => normalized16(im.into_raw()),
            DynamicImage::ImageLumaA16(im) => normalized16(im.into_raw()),
            DynamicImage::ImageRgb16(im) => normalized16(im.into_raw()),
            DynamicImage::ImageRgba16(im) => normalized16(im.into_raw()),
            _ => decoded
                .into_bytes()
                .into_iter()
                .map(|v| v as f32 / 255.)
                .collect(),
        };
        let mut result = Self::new(w as usize, h as usize, channels, data)?;
        result.bits = bits;
        Ok(result)
    }
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let (w, h) = (self.width as u32, self.height as u32);
        let image = if self.bits == 16 {
            let data: Vec<u16> = self
                .data
                .iter()
                .map(|v| (v.clamp(0., 1.) * 65535.).round() as u16)
                .collect();
            match self.channels {
                1 => DynamicImage::ImageLuma16(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                2 => DynamicImage::ImageLumaA16(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                3 => DynamicImage::ImageRgb16(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                4 => DynamicImage::ImageRgba16(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                _ => return Err("Invalid channel count".into()),
            }
        } else {
            let data: Vec<u8> = self
                .data
                .iter()
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
                .collect();
            match self.channels {
                1 => DynamicImage::ImageLuma8(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                2 => DynamicImage::ImageLumaA8(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                3 => DynamicImage::ImageRgb8(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                4 => DynamicImage::ImageRgba8(
                    ImageBuffer::from_raw(w, h, data).ok_or("Invalid image")?,
                ),
                _ => return Err("Invalid channel count".into()),
            }
        };
        let mut bytes = Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(bytes.into_inner())
    }
    pub fn crop(&self, rect: [u32; 4]) -> Result<Self, String> {
        let [x, y, r, b] = rect.map(|v| v as usize);
        if r > self.width || b > self.height || r <= x || b <= y {
            return Err("Crop is outside the current layer input".into());
        }
        let mut data = Vec::with_capacity((r - x) * (b - y) * self.channels);
        for row in y..b {
            data.extend_from_slice(
                &self.data[(row * self.width + x) * self.channels
                    ..(row * self.width + r) * self.channels],
            );
        }
        let mut result = Self::new(r - x, b - y, self.channels, data)?;
        result.bits = self.bits;
        Ok(result)
    }
    pub fn pixel(&self, x: usize, y: usize) -> &[f32] {
        let i = (y * self.width + x) * self.channels;
        &self.data[i..i + self.channels]
    }
    pub fn rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width * self.height * 4);
        for p in self.data.chunks_exact(self.channels) {
            let colour = if self.channels <= 2 {
                [p[0], p[0], p[0]]
            } else {
                [p[0], p[1], p[2]]
            };
            out.extend(
                colour
                    .into_iter()
                    .map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
            );
            out.push(if self.channels == 2 || self.channels == 4 {
                (p[self.channels - 1].clamp(0., 1.) * 255.).round() as u8
            } else {
                255
            });
        }
        out
    }
    pub fn sample(&self, x: f32, y: f32, kind: MapKind) -> Vec<f32> {
        let x = x.clamp(0., (self.width - 1) as f32);
        let y = y.clamp(0., (self.height - 1) as f32);
        let (ix, iy) = (x.floor() as usize, y.floor() as usize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let points = [
            (ix, iy, (1. - fx) * (1. - fy)),
            ((ix + 1).min(self.width - 1), iy, fx * (1. - fy)),
            (ix, (iy + 1).min(self.height - 1), (1. - fx) * fy),
            (
                (ix + 1).min(self.width - 1),
                (iy + 1).min(self.height - 1),
                fx * fy,
            ),
        ];
        let mut out = vec![0.; self.channels];
        for (x, y, weight) in points {
            let value = encode_work(self.pixel(x, y), kind);
            for c in 0..self.channels {
                out[c] += weight * value[c];
            }
        }
        decode_work(&out, kind)
    }
    pub fn resize(&self, width: usize, height: usize, kind: MapKind) -> Result<Self, String> {
        if width < 8 || height < 8 || width.checked_mul(height).is_none_or(|n| n > 40_000_000) {
            return Err("Invalid resize footprint".into());
        }
        let mut data = Vec::with_capacity(width * height * self.channels);
        for y in 0..height {
            for x in 0..width {
                data.extend(self.sample(
                    x as f32 * (self.width - 1) as f32 / (width - 1) as f32,
                    y as f32 * (self.height - 1) as f32 / (height - 1) as f32,
                    kind,
                ));
            }
        }
        let mut result = Self::new(width, height, self.channels, data)?;
        result.bits = self.bits;
        Ok(result)
    }
}

pub fn linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
pub fn srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.max(0.).powf(1. / 2.4) - 0.055
    }
}
pub fn encode_work(pixel: &[f32], kind: MapKind) -> Vec<f32> {
    if kind == MapKind::Normal {
        return pixel.iter().map(|v| v * 2. - 1.).collect();
    }
    if kind == MapKind::Data {
        return pixel.to_vec();
    }
    let alpha = matches!(pixel.len(), 2 | 4);
    let colours = pixel.len() - usize::from(alpha);
    let a = if alpha { pixel[pixel.len() - 1] } else { 1. };
    pixel
        .iter()
        .enumerate()
        .map(|(c, v)| if c < colours { linear(*v) * a } else { *v })
        .collect()
}
pub fn decode_work(pixel: &[f32], kind: MapKind) -> Vec<f32> {
    if kind == MapKind::Normal {
        let length = pixel.iter().map(|v| v * v).sum::<f32>().sqrt();
        return if length < 1e-8 {
            vec![0.5, 0.5, 1.]
        } else {
            pixel.iter().map(|v| v / length * 0.5 + 0.5).collect()
        };
    }
    if kind == MapKind::Data {
        return pixel.to_vec();
    }
    let alpha = matches!(pixel.len(), 2 | 4);
    let colours = pixel.len() - usize::from(alpha);
    let a = if alpha { pixel[pixel.len() - 1] } else { 1. };
    pixel
        .iter()
        .enumerate()
        .map(|(c, v)| {
            if c < colours {
                srgb(if a > 1e-8 { v / a } else { 0. })
            } else {
                *v
            }
        })
        .collect()
}
