//! Row-streamed PSD map containers, not an authored material-stack conversion.
//! Structure: https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/
//! 16-bit layers use the Photoshop Lr16 tagged block; merged pixels stay planar.
use super::{
    super::evaluator::EvaluatedSet,
    OutputMap,
    template::{OutputDefinition, SourceSampler},
};
use std::io::Write;

const MAX_PSD_BYTES: u64 = 2 * 1024 * 1024 * 1024;

struct Layout {
    records: Vec<Vec<u8>>,
    layer_body: u32,
    body_padding: usize,
    mask_size: u32,
    visible: usize,
}

fn u16be(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_be_bytes());
}
fn u32be(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_be_bytes());
}

fn layout(size: [u32; 2], definitions: &[OutputDefinition], depth: u8) -> Result<Layout, String> {
    super::super::validate_resolution(size)?;
    super::validate_bit_depth(depth)?;
    if !(1..=32).contains(&definitions.len()) {
        return Err("PSD needs 1–32 selected output maps".into());
    }
    let visible = definitions
        .iter()
        .position(|d| d.binding == Some(OutputMap::BaseColor))
        .unwrap_or(0);
    let samples = u64::from(size[0]) * u64::from(size[1]);
    let channel_bytes = samples * u64::from(depth / 8) + 2;
    let mut records = Vec::new();
    let mut keys = std::collections::BTreeSet::new();
    for (index, definition) in definitions.iter().enumerate() {
        definition.validate()?;
        if !keys.insert(definition.id.to_ascii_lowercase()) {
            return Err("PSD map keys must be unique".into());
        }
        if depth == 8 && definition.has_height() {
            return Err("PSD containing physical height needs 16-bit document precision".into());
        }
        if definition.bit_depth.is_some_and(|bits| bits != depth) {
            return Err(
                "PSD maps share one document precision; remove conflicting per-map precision"
                    .into(),
            );
        }
        if definition.format.is_some() {
            return Err(
                "PSD maps share one container format; remove per-map raster format overrides"
                    .into(),
            );
        }
        let label = if definition.label.is_empty() {
            &definition.id
        } else {
            &definition.label
        };
        let unicode: Vec<u16> = label.encode_utf16().collect();
        let mut extra = vec![0; 8]; // No layer mask or blending ranges.
        extra.push(definition.id.len() as u8);
        extra.extend_from_slice(definition.id.as_bytes());
        while !extra.len().is_multiple_of(4) {
            extra.push(0);
        }
        extra.extend_from_slice(b"8BIMluni");
        u32be(&mut extra, 4 + unicode.len() as u32 * 2);
        u32be(&mut extra, unicode.len() as u32);
        for unit in unicode {
            u16be(&mut extra, unit);
        }
        extra.extend_from_slice(b"8BIMlyid");
        u32be(&mut extra, 4);
        u32be(&mut extra, index as u32 + 1);
        let mut record = Vec::new();
        for value in [0, 0, size[1], size[0]] {
            u32be(&mut record, value);
        }
        u16be(&mut record, 4);
        for id in [0i16, 1, 2, -1] {
            record.extend_from_slice(&id.to_be_bytes());
            u32be(&mut record, channel_bytes as u32);
        }
        record.extend_from_slice(b"8BIMnorm");
        record.extend_from_slice(&[255, 0, 8 | if index == visible { 0 } else { 2 }, 0]);
        u32be(&mut record, extra.len() as u32);
        record.extend(extra);
        records.push(record);
    }
    let unpadded = 2
        + records.iter().map(|r| r.len() as u64).sum::<u64>()
        + definitions.len() as u64 * 4 * channel_bytes;
    let body_padding = ((4 - unpadded % 4) % 4) as usize;
    let layer_body = unpadded + body_padding as u64;
    let mask_size = layer_body + if depth == 16 { 20 } else { 8 };
    let total = 40 + mask_size + 4 * samples * u64::from(depth / 8);
    if total > MAX_PSD_BYTES || mask_size > u32::MAX as u64 {
        return Err(
            "PSD map container exceeds its 2 GiB budget; export fewer maps or lower resolution"
                .into(),
        );
    }
    Ok(Layout {
        records,
        layer_body: layer_body as u32,
        body_padding,
        mask_size: mask_size as u32,
        visible,
    })
}

pub fn estimated_size(
    size: [u32; 2],
    definitions: &[OutputDefinition],
    depth: u8,
) -> Result<u64, String> {
    let plan = layout(size, definitions, depth)?;
    Ok(40
        + u64::from(plan.mask_size)
        + u64::from(size[0]) * u64::from(size[1]) * 4 * u64::from(depth / 8))
}

fn write(writer: &mut dyn Write, bytes: &[u8]) -> Result<(), String> {
    writer.write_all(bytes).map_err(|e| e.to_string())
}

fn plane(
    writer: &mut dyn Write,
    source: &SourceSampler<'_>,
    size: [u32; 2],
    depth: u8,
    channel: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let [w, h] = size.map(|v| v as usize);
    let mut row = Vec::new();
    row.try_reserve_exact(w * depth as usize / 8)
        .map_err(|_| "Cannot allocate PSD row")?;
    let count = source.definition.channels.len();
    let component = match (count, channel) {
        (1, 0..=2) | (2, 0..=2) => Some(0),
        (2, 3) => Some(1),
        (3, 3) | (1, 3) => None,
        _ => Some(channel),
    };
    for y in 0..h {
        if cancelled() {
            return Err("PSD export cancelled".into());
        }
        row.clear();
        for x in 0..w {
            let value = if let Some(c) = component {
                source.sample(y * w + x, c)?
            } else {
                1.
            };
            if depth == 16 {
                u16be(&mut row, (value.clamp(0., 1.) * 65535.).round() as u16);
            } else {
                row.push((value.clamp(0., 1.) * 255.).round() as u8);
            }
        }
        write(writer, &row)?;
    }
    Ok(())
}

pub fn write_psd(
    writer: &mut dyn Write,
    set: &EvaluatedSet,
    definitions: &[OutputDefinition],
    depth: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancelled() {
        return Err("PSD export cancelled".into());
    }
    let plan = layout(set.resolution, definitions, depth)?;
    let sources = definitions
        .iter()
        .map(|d| SourceSampler::new(set, d, cancelled))
        .collect::<Result<Vec<_>, _>>()?;
    let mut header = Vec::new();
    header.extend_from_slice(b"8BPS");
    u16be(&mut header, 1);
    header.extend_from_slice(&[0; 6]);
    u16be(&mut header, 4);
    u32be(&mut header, set.resolution[1]);
    u32be(&mut header, set.resolution[0]);
    u16be(&mut header, depth as u16);
    u16be(&mut header, 3);
    u32be(&mut header, 0);
    u32be(&mut header, 0); // RGB color mode; no image resources/ICC transform.
    u32be(&mut header, plan.mask_size);
    if depth == 16 {
        u32be(&mut header, 0);
        u32be(&mut header, 0); // Empty legacy layer info and global mask.
        header.extend_from_slice(b"8BIMLr16");
        u32be(&mut header, plan.layer_body);
    } else {
        u32be(&mut header, plan.layer_body);
    }
    header.extend_from_slice(&(-(definitions.len() as i16)).to_be_bytes());
    write(writer, &header)?;
    for record in &plan.records {
        write(writer, record)?;
    }
    for source in &sources {
        for channel in 0..4 {
            write(writer, &[0, 0])?;
            plane(writer, source, set.resolution, depth, channel, cancelled)?;
        }
    }
    write(writer, &[0; 4][..plan.body_padding])?;
    if depth == 8 {
        write(writer, &[0; 4])?;
    }
    write(writer, &[0; 2])?;
    for channel in 0..4 {
        plane(
            writer,
            &sources[plan.visible],
            set.resolution,
            depth,
            channel,
            cancelled,
        )?;
    }
    if cancelled() {
        return Err("PSD export cancelled".into());
    }
    Ok(())
}
