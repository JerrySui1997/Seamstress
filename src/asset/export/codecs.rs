//! Integer raster encoders. Do not silently discard alpha or sample precision.
use super::template::OutputFormat;
use crate::pixels::Pixels;
use image::{DynamicImage, ImageBuffer, ImageFormat};
use std::io::{self, Cursor, Seek, SeekFrom, Write};

const MAX_ENCODED_BYTES: usize = 512 * 1024 * 1024;

struct ControlledCursor<'a> {
    inner: Cursor<Vec<u8>>,
    cancelled: &'a dyn Fn() -> bool,
}
impl Write for ControlledCursor<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if (self.cancelled)() {
            return Err(io::Error::other("Export cancelled"));
        }
        let count = buf.len().min(65536);
        let end = self
            .inner
            .position()
            .checked_add(count as u64)
            .filter(|n| *n <= MAX_ENCODED_BYTES as u64)
            .ok_or_else(|| io::Error::other("Encoded output exceeds its 512 MiB file budget"))?
            as usize;
        if end > self.inner.get_ref().len() {
            let extra = end - self.inner.get_ref().len();
            self.inner
                .get_mut()
                .try_reserve(extra)
                .map_err(io::Error::other)?;
        }
        self.inner.write(&buf[..count])
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
impl Seek for ControlledCursor<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let before = self.inner.position();
        let after = self.inner.seek(pos)?;
        if after > MAX_ENCODED_BYTES as u64 {
            self.inner.set_position(before);
            return Err(io::Error::other(
                "Encoded output exceeds its 512 MiB file budget",
            ));
        }
        Ok(after)
    }
}

pub fn validate_raster(
    format: OutputFormat,
    bits: u8,
    channels: usize,
    quality: u8,
) -> Result<(), String> {
    if !matches!(bits, 8 | 16) || !(1..=4).contains(&channels) {
        return Err("Raster output needs 1–4 channels at 8 or 16 bits".into());
    }
    if matches!(format, OutputFormat::Tga | OutputFormat::Jpeg) && bits != 8 {
        return Err("TGA/JPEG store 8-bit samples; choose PNG/TIFF to retain 16-bit data".into());
    }
    if format == OutputFormat::Jpeg {
        if !matches!(channels, 1 | 3) {
            return Err(
                "JPEG cannot preserve alpha; choose a grayscale/RGB template or PNG/TIFF/TGA"
                    .into(),
            );
        }
        if !(1..=100).contains(&quality) {
            return Err("JPEG quality must be 1–100".into());
        }
    }
    if format == OutputFormat::Tiff && channels == 2 {
        return Err("Use PNG for grayscale+alpha, or use an RGBA TIFF template".into());
    }
    if format == OutputFormat::Psd {
        return Err("PSD is a set-level map container, not a standalone raster codec".into());
    }
    Ok(())
}

pub fn encode_raster(
    pixels: &Pixels,
    format: OutputFormat,
    quality: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    super::super::validate_resolution([pixels.width as u32, pixels.height as u32])?;
    validate_raster(format, pixels.bits, pixels.channels, quality)?;
    if pixels.width > 8192
        || pixels.height > 8192
        || pixels.data.len() != pixels.width * pixels.height * pixels.channels
    {
        return Err("Raster output dimensions or sample count disagree".into());
    }
    let [w, h] = [pixels.width as u32, pixels.height as u32];
    let image = if pixels.bits == 16 {
        let mut data = Vec::new();
        data.try_reserve_exact(pixels.data.len())
            .map_err(|_| "Cannot allocate 16-bit export samples")?;
        for chunk in pixels.data.chunks(16384) {
            if cancelled() {
                return Err("Export cancelled".into());
            }
            for &v in chunk {
                if !v.is_finite() {
                    return Err("Raster output contains non-finite samples".into());
                }
                data.push((v.clamp(0., 1.) * 65535.).round() as u16);
            }
        }
        match pixels.channels {
            1 => DynamicImage::ImageLuma16(
                ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?,
            ),
            2 => DynamicImage::ImageLumaA16(
                ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?,
            ),
            3 => {
                DynamicImage::ImageRgb16(ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?)
            }
            _ => DynamicImage::ImageRgba16(
                ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?,
            ),
        }
    } else {
        let mut data = Vec::new();
        data.try_reserve_exact(pixels.data.len())
            .map_err(|_| "Cannot allocate 8-bit export samples")?;
        for chunk in pixels.data.chunks(16384) {
            if cancelled() {
                return Err("Export cancelled".into());
            }
            for &v in chunk {
                if !v.is_finite() {
                    return Err("Raster output contains non-finite samples".into());
                }
                data.push((v.clamp(0., 1.) * 255.).round() as u8);
            }
        }
        match pixels.channels {
            1 => {
                DynamicImage::ImageLuma8(ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?)
            }
            2 => DynamicImage::ImageLumaA8(
                ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?,
            ),
            3 => {
                DynamicImage::ImageRgb8(ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?)
            }
            _ => {
                DynamicImage::ImageRgba8(ImageBuffer::from_raw(w, h, data).ok_or("Invalid raster")?)
            }
        }
    };
    let mut writer = ControlledCursor {
        inner: Cursor::new(Vec::new()),
        cancelled,
    };
    if format == OutputFormat::Jpeg {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, quality)
            .encode_image(&image)
            .map_err(|e| e.to_string())?;
    } else if format == OutputFormat::Tga {
        // The dependency's RLE packets can span scanlines, which fails in
        // independent gray+alpha readers. Raw TGA keeps every sample portable.
        image::codecs::tga::TgaEncoder::new(&mut writer)
            .disable_rle()
            .encode(image.as_bytes(), w, h, image.color().into())
            .map_err(|e| e.to_string())?;
    } else {
        image
            .write_to(
                &mut writer,
                match format {
                    OutputFormat::Png => ImageFormat::Png,
                    OutputFormat::Tiff => ImageFormat::Tiff,
                    _ => unreachable!(),
                },
            )
            .map_err(|e| e.to_string())?;
    }
    if cancelled() {
        return Err("Export cancelled".into());
    }
    Ok(writer.inner.into_inner())
}
