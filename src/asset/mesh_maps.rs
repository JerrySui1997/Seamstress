//! Typed geometry-map data. These roles never extend beauty/PBR channels.
use serde::{Deserialize, Serialize};
mod bindings;
pub use bindings::*;
mod bake;
pub use bake::{BakeEstimate, BakedMaps, MAX_OUTPUT_BYTES, bake, estimate};
mod geometry;
mod io;
pub use io::*;
#[cfg(test)]
mod preset_tests;

pub const DEFAULT_RESOLUTION: [u32; 2] = [1024, 1024];
pub const MAX_DIMENSION: u32 = 2048;
pub const MAGIC: &[u8; 8] = b"TWMESH01";
const HEADER_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum MeshMapKind {
    Ao,
    Curvature,
    ObjectNormal,
    Position,
}

impl MeshMapKind {
    pub const ALL: [Self; 4] = [
        Self::Ao,
        Self::Curvature,
        Self::ObjectNormal,
        Self::Position,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Ao => "ao",
            Self::Curvature => "curvature",
            Self::ObjectNormal => "object_normal",
            Self::Position => "position",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Ao => "Ambient occlusion",
            Self::Curvature => "Signed curvature",
            Self::ObjectNormal => "Object normal",
            Self::Position => "Object position",
        }
    }
}

#[derive(Debug)]
pub struct DecodedMap {
    pub kind: MeshMapKind,
    pub resolution: [u32; 2],
    /// Top-left row order; RGB is typed data and alpha is map coverage.
    pub pixels: Vec<[f32; 4]>,
}

pub fn decoded_bytes(resolution: [u32; 2]) -> Result<usize, String> {
    if resolution
        .iter()
        .any(|&size| size == 0 || size > MAX_DIMENSION)
    {
        return Err("Mesh maps require dimensions in 1–2048; 1K is the default".into());
    }
    (resolution[0] as usize)
        .checked_mul(resolution[1] as usize)
        .and_then(|pixels| pixels.checked_mul(16))
        .ok_or_else(|| "Mesh-map allocation overflow".into())
}

pub fn is_blob(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn encode_blob(
    kind: MeshMapKind,
    resolution: [u32; 2],
    pixels: &[[f32; 4]],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    cancelled(cancel)?;
    let payload = decoded_bytes(resolution)?;
    if pixels.len() != payload / 16 {
        return Err("Mesh-map dimensions do not match its pixels".into());
    }
    encode_with(kind, resolution, cancel, |i| Ok(pixels[i]))
}

fn encode_with(
    kind: MeshMapKind,
    resolution: [u32; 2],
    cancel: &dyn Fn() -> bool,
    mut sample: impl FnMut(usize) -> Result<[f32; 4], String>,
) -> Result<Vec<u8>, String> {
    cancelled(cancel)?;
    let payload = decoded_bytes(resolution)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(HEADER_BYTES + payload)
        .map_err(|_| "Mesh-map allocation failed")?;
    bytes.extend_from_slice(MAGIC);
    for word in [1, kind as u32, resolution[0], resolution[1], 4, 0] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    for i in 0..payload / 16 {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        let pixel = sample(i)?;
        validate_pixel(kind, &pixel)?;
        for value in pixel {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    Ok(bytes)
}

/// Allocation-free preflight for the consumer's existing decoded-input budget.
pub fn blob_info(bytes: &[u8]) -> Result<(MeshMapKind, [u32; 2]), String> {
    if bytes.len() < HEADER_BYTES || !is_blob(bytes) {
        return Err("Expected a canonical mesh-map blob".into());
    }
    let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    if word(8) != 1 || word(24) != 4 || word(28) != 0 {
        return Err("Unsupported mesh-map version or layout".into());
    }
    let kind = match word(12) {
        0 => MeshMapKind::Ao,
        1 => MeshMapKind::Curvature,
        2 => MeshMapKind::ObjectNormal,
        3 => MeshMapKind::Position,
        _ => return Err("Unknown mesh-map role".into()),
    };
    let resolution = [word(16), word(20)];
    if bytes.len() != HEADER_BYTES + decoded_bytes(resolution)? {
        return Err("Mesh-map payload length does not match its dimensions".into());
    }
    Ok((kind, resolution))
}

pub fn decode_blob(bytes: &[u8], cancel: &dyn Fn() -> bool) -> Result<DecodedMap, String> {
    cancelled(cancel)?;
    let (kind, resolution) = blob_info(bytes)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(decoded_bytes(resolution)? / 16)
        .map_err(|_| "Mesh-map allocation failed")?;
    for (i, raw) in bytes[HEADER_BYTES..].chunks_exact(16).enumerate() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        let pixel =
            std::array::from_fn(|c| f32::from_le_bytes(raw[c * 4..c * 4 + 4].try_into().unwrap()));
        validate_pixel(kind, &pixel)?;
        pixels.push(pixel);
    }
    Ok(DecodedMap {
        kind,
        resolution,
        pixels,
    })
}

fn cancelled(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Mesh-map processing cancelled".into())
    } else {
        Ok(())
    }
}

fn validate_pixel(kind: MeshMapKind, pixel: &[f32; 4]) -> Result<(), String> {
    if pixel.iter().any(|v| !v.is_finite()) || !(0. ..=1.).contains(&pixel[3]) {
        return Err("Mesh-map data and coverage must be finite; coverage is [0,1]".into());
    }
    match kind {
        MeshMapKind::Ao | MeshMapKind::Curvature
            if pixel[0] != pixel[1] || pixel[0] != pixel[2] =>
        {
            return Err("Scalar mesh-map RGB components must agree".into());
        }
        MeshMapKind::ObjectNormal
            if pixel[3] > 0.
                && (pixel[..3].iter().map(|v| v * v).sum::<f32>() - 1.).abs() > 1e-3 =>
        {
            return Err("Covered object normals must have unit length".into());
        }
        _ => {}
    }
    if matches!(kind, MeshMapKind::Ao | MeshMapKind::Position)
        && pixel[..3].iter().any(|v| !(0. ..=1.).contains(v))
    {
        return Err("AO and normalized position require RGB in [0,1]".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn canonical_roles_keep_signed_data_coverage_and_dimensions() {
        for (kind, pixels) in [
            (MeshMapKind::Ao, [[0.25, 0.25, 0.25, 1.], [1., 1., 1., 0.]]),
            (
                MeshMapKind::Curvature,
                [[-7., -7., -7., 1.], [12., 12., 12., 0.5]],
            ),
            (
                MeshMapKind::ObjectNormal,
                [[-1., 0., 0., 1.], [0., 1., 0., 1.]],
            ),
            (
                MeshMapKind::Position,
                [[0.1, 0.5, 0.9, 1.], [0., 0., 0., 0.]],
            ),
        ] {
            let bytes = encode_blob(kind, [2, 1], &pixels, &|| false).unwrap();
            assert!(is_blob(&bytes));
            assert_eq!(bytes.len(), HEADER_BYTES + decoded_bytes([2, 1]).unwrap());
            let decoded = decode_blob(&bytes, &|| false).unwrap();
            assert_eq!(decoded.kind, kind);
            assert_eq!(decoded.resolution, [2, 1]);
            assert_eq!(decoded.pixels, pixels);
        }
    }

    #[test]
    fn malformed_headers_values_and_sizes_reject_before_acceptance() {
        assert!(decoded_bytes([0, 1]).is_err());
        assert!(decoded_bytes([MAX_DIMENSION + 1, 1]).is_err());
        assert!(encode_blob(MeshMapKind::Ao, [2, 1], &[[1.; 4]], &|| false).is_err());
        for (kind, pixel) in [
            (MeshMapKind::Ao, [-0.1, -0.1, -0.1, 1.]),
            (MeshMapKind::Curvature, [f32::NAN, 0., 0., 1.]),
            (MeshMapKind::ObjectNormal, [0., 0., 0., 1.]),
            (MeshMapKind::Position, [1.1, 0., 0., 1.]),
            (MeshMapKind::Ao, [0.5, 0.5, 0.5, 1.1]),
        ] {
            assert!(encode_blob(kind, [1, 1], &[pixel], &|| false).is_err());
        }
        let bytes =
            encode_blob(MeshMapKind::Ao, [1, 1], &[[0.5, 0.5, 0.5, 1.]], &|| false).unwrap();
        for offset in [8, 12, 16, 24, 28] {
            let mut changed = bytes.clone();
            changed[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(
                decode_blob(&changed, &|| false).is_err(),
                "header offset {offset}"
            );
        }
        assert!(decode_blob(&bytes[..bytes.len() - 1], &|| false).is_err());
    }

    #[test]
    fn cancellation_interrupts_map_value_traversal() {
        let input = vec![[1.; 4]; 4096];
        let checks = Cell::new(0);
        assert!(
            encode_blob(MeshMapKind::Ao, [64, 64], &input, &|| {
                checks.set(checks.get() + 1);
                checks.get() > 1
            })
            .unwrap_err()
            .contains("cancelled")
        );
        assert!(checks.get() > 1);
        let bytes = encode_blob(MeshMapKind::Ao, [64, 64], &input, &|| false).unwrap();
        checks.set(0);
        assert!(
            decode_blob(&bytes, &|| {
                checks.set(checks.get() + 1);
                checks.get() > 1
            })
            .unwrap_err()
            .contains("cancelled")
        );
        assert!(checks.get() > 1);
    }
}
