//! Independent known-answer fixtures for export-only transformations.
use std::{collections::BTreeMap, sync::Arc};
use texture_workshop::{
    asset::{
        Channel,
        evaluator::EvaluatedSet,
        export::{
            padding::{PaddingMode, PaddingSettings, nearest_sources},
            template::{Component, OutputDefinition, OutputSemantic, OutputTemplate, pack_output},
        },
    },
    pixels::Pixels,
};

fn small_pixels(width: usize, height: usize, channels: usize, data: Vec<f32>) -> Pixels {
    assert_eq!(data.len(), width * height * channels);
    Pixels {
        width,
        height,
        channels,
        data,
        bits: 8,
    }
}

// Decode the actual image format without the legacy tile-input minimum of 8x8.
fn decode_small(bytes: &[u8]) -> Pixels {
    use image::DynamicImage;
    let decoded = image::load_from_memory(bytes).unwrap();
    let (width, height, channels) = (
        decoded.width() as usize,
        decoded.height() as usize,
        decoded.color().channel_count() as usize,
    );
    let bits = (decoded.color().bits_per_pixel() / channels as u16) as u8;
    let normalize = |v: Vec<u16>| v.into_iter().map(|v| v as f32 / 65535.).collect();
    let data = match decoded {
        DynamicImage::ImageLuma16(v) => normalize(v.into_raw()),
        DynamicImage::ImageLumaA16(v) => normalize(v.into_raw()),
        DynamicImage::ImageRgb16(v) => normalize(v.into_raw()),
        DynamicImage::ImageRgba16(v) => normalize(v.into_raw()),
        v => v
            .into_bytes()
            .into_iter()
            .map(|v| v as f32 / 255.)
            .collect(),
    };
    Pixels {
        width,
        height,
        channels,
        bits,
        data,
    }
}

fn evaluated() -> EvaluatedSet {
    let maps = Channel::ALL
        .into_iter()
        .map(|channel| {
            let data = (0..8)
                .flat_map(|i| match channel {
                    Channel::BaseColor => [0.1 + i as f32 * 0.01, 0.2, 0.3, 1.],
                    Channel::Normal => [0.25, 0.75, 1., 1.],
                    Channel::Roughness => [0.25; 4],
                    Channel::Metallic => [0.7; 4],
                    Channel::Height => [-0.002 + i as f32 * 0.001; 4],
                    _ => channel.default_value(),
                })
                .collect();
            (channel, Arc::new(small_pixels(4, 2, 4, data)))
        })
        .collect::<BTreeMap<_, _>>();
    EvaluatedSet {
        texture_set_id: 1,
        resolution: [4, 2],
        maps,
    }
}

#[test]
fn packed_asset_maps_keep_one_pixel_axes_without_tile_image_limits() {
    use texture_workshop::asset::export::{codecs::encode_raster, template::OutputFormat};
    let definition = OutputTemplate::default()
        .outputs
        .into_iter()
        .find(|o| o.id == "normal")
        .unwrap();
    for [w, h] in [[1, 1], [1, 9], [9, 1]] {
        let set = EvaluatedSet {
            texture_set_id: 1,
            resolution: [w, h],
            maps: Channel::ALL
                .into_iter()
                .map(|channel| {
                    let data = channel.default_value().repeat((w * h) as usize);
                    (
                        channel,
                        Arc::new(small_pixels(w as usize, h as usize, 4, data)),
                    )
                })
                .collect(),
        };
        let packed = pack_output(&set, &definition, 16, &|| false).unwrap();
        assert_eq!(
            (
                packed.pixels.width,
                packed.pixels.height,
                packed.pixels.channels
            ),
            (w as usize, h as usize, 3)
        );
        for format in [OutputFormat::Png, OutputFormat::Tiff] {
            let decoded =
                decode_small(&encode_raster(&packed.pixels, format, 95, &|| false).unwrap());
            assert_eq!(
                (decoded.width, decoded.height, decoded.bits),
                (w as usize, h as usize, 16)
            );
            assert_eq!(decoded.data, packed.pixels.data);
        }
    }
}

#[test]
fn custom_orm_swizzle_constants_and_height_use_independent_expected_samples() {
    let output: OutputDefinition = serde_json::from_value(serde_json::json!({
        "id":"orm", "label":"Occlusion / roughness / metallic", "semantic":"data", "channels":[
            {"source":"constant","value":0.9},
            {"source":"channel","channel":"roughness","component":0,"invert":true},
            {"source":"channel","channel":"metallic","component":0},
            {"source":"height"}
        ]
    }))
    .unwrap();
    let set = evaluated();
    let original = set.maps[&Channel::Height].data.clone();
    let packed = pack_output(&set, &output, 16, &|| false).unwrap();
    assert_eq!(
        (
            packed.pixels.width,
            packed.pixels.height,
            packed.pixels.channels
        ),
        (4, 2, 4)
    );
    for i in 0..8 {
        let pixel = packed.pixels.pixel(i % 4, i / 4);
        for (actual, expected) in pixel.iter().zip([0.9, 0.75, 0.7, i as f32 / 7.]) {
            assert!((*actual - expected).abs() < 1e-6, "pixel {i}: {pixel:?}");
        }
    }
    let range = packed.height_range.unwrap();
    assert!((range[0] + 0.002).abs() < 1e-9 && (range[1] - 0.005).abs() < 1e-9);
    assert_eq!(set.maps[&Channel::Height].data, original);
    assert!(pack_output(&set, &output, 16, &|| true).is_err());
}

#[test]
fn templates_reject_path_escape_duplicates_bad_sources_and_preserve_normal_intent() {
    let mut template = OutputTemplate::default();
    template.filename = "{set}_{map}_{width}x{height}".into();
    assert_eq!(
        template
            .filename_for("normal", "Cloth / red", 7, [4, 2])
            .unwrap(),
        "Cloth_red_normal_4x2"
    );
    for pattern in [
        "../{map}",
        "{unknown}",
        "C:{map}",
        "CON",
        "foo.",
        "x\\{map}",
        "",
    ] {
        template.filename = pattern.into();
        assert!(
            template.filename_for("normal", "cloth", 7, [4, 2]).is_err(),
            "{pattern}"
        );
    }
    template = OutputTemplate::default();
    template.outputs.push(template.outputs[0].clone());
    assert!(template.validate().is_err());
    let mut normal = OutputTemplate::default()
        .outputs
        .into_iter()
        .find(|v| v.id == "normal")
        .unwrap();
    if let Component::Channel { invert, .. } = &mut normal.channels[1] {
        *invert = true;
    }
    let packed = pack_output(&evaluated(), &normal, 16, &|| false).unwrap();
    assert_eq!(packed.normal_convention, Some("-Y"));
    assert_eq!(&packed.pixels.data[..3], &[0.25, 0.25, 1.]);
    normal.semantic = OutputSemantic::Data;
    normal.channels = vec![Component::Channel {
        channel: Channel::Height,
        component: 0,
        invert: false,
    }];
    assert!(
        normal.validate().is_err(),
        "metres need explicit height normalization"
    );
}

#[test]
fn exact_padding_field_matches_bruteforce_ties_borders_and_width_limit() {
    for [width, height] in [[1, 9], [9, 1], [7, 5], [16, 8]] {
        let mut coverage = vec![false; width * height];
        for (i, value) in coverage.iter_mut().enumerate() {
            *value = (i * 17 + 3) % 11 < 2;
        }
        for radius in [None, Some(0), Some(1), Some(3)] {
            let settings = PaddingSettings {
                mode: if radius.is_none() {
                    PaddingMode::Infinite
                } else {
                    PaddingMode::Dilate
                },
                width: radius.unwrap_or(0),
            };
            let actual =
                nearest_sources([width as u32, height as u32], &coverage, settings, &|| {
                    false
                })
                .unwrap();
            for (i, source) in actual.iter().enumerate() {
                let expected = coverage
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| **v)
                    .map(|(j, _)| {
                        let dx = (i % width).abs_diff(j % width);
                        let dy = (i / width).abs_diff(j / width);
                        (dx * dx + dy * dy, j)
                    })
                    .min()
                    .filter(|(d, _)| radius.is_none_or(|r| *d <= r as usize * r as usize))
                    .map(|(_, j)| j as u32);
                assert_eq!(*source, expected, "{width}x{height} at {i}, {radius:?}");
            }
        }
    }
    let settings = PaddingSettings {
        mode: PaddingMode::Infinite,
        width: 0,
    };
    assert_eq!(
        nearest_sources([4, 2], &[false; 8], settings, &|| false).unwrap(),
        vec![None; 8]
    );
    assert!(nearest_sources([4, 2], &[true; 8], settings, &|| true).is_err());
}

#[test]
fn raster_codecs_preserve_precision_alpha_and_fail_instead_of_discarding_samples() {
    use std::cell::Cell;
    use texture_workshop::asset::export::{codecs::encode_raster, template::OutputFormat};
    for bits in [8, 16] {
        for channels in [1, 2, 3, 4] {
            let mut pixels = small_pixels(
                4,
                2,
                channels,
                (0..8 * channels).map(|i| (i % 7) as f32 / 6.).collect(),
            );
            pixels.bits = bits;
            for format in [OutputFormat::Png, OutputFormat::Tiff] {
                if channels == 2 && format == OutputFormat::Tiff {
                    assert!(encode_raster(&pixels, format, 95, &|| false).is_err());
                    continue;
                }
                let bytes = encode_raster(&pixels, format, 95, &|| false).unwrap();
                if format == OutputFormat::Png {
                    assert_eq!(bytes, pixels.png().unwrap());
                }
                let result = decode_small(&bytes);
                assert_eq!(
                    (result.width, result.height, result.bits, result.channels),
                    (4, 2, bits, channels)
                );
                for (a, b) in result.data.iter().zip(&pixels.data) {
                    assert!((a - b).abs() < 0.51 / if bits == 16 { 65535. } else { 255. });
                }
            }
            if bits == 8 {
                let bytes = encode_raster(&pixels, OutputFormat::Tga, 95, &|| false).unwrap();
                assert!(
                    matches!(bytes[2], 2 | 3),
                    "TGA must use reader-compatible uncompressed pixels"
                );
                let decoded =
                    image::load_from_memory_with_format(&bytes, image::ImageFormat::Tga).unwrap();
                assert_eq!((decoded.width(), decoded.height()), (4, 2));
                assert_eq!(
                    decoded.into_bytes(),
                    pixels
                        .data
                        .iter()
                        .map(|v| (v * 255.).round() as u8)
                        .collect::<Vec<_>>()
                );
            } else {
                assert!(encode_raster(&pixels, OutputFormat::Tga, 95, &|| false).is_err());
            }
            if bits == 16 || matches!(channels, 2 | 4) {
                assert!(encode_raster(&pixels, OutputFormat::Jpeg, 95, &|| false).is_err());
            }
            assert!(encode_raster(&pixels, OutputFormat::Png, 95, &|| true).is_err());
        }
    }
    let pixels = Pixels::new(8, 8, 3, [0.4, 0.6, 0.2].repeat(64)).unwrap();
    let jpeg = encode_raster(&pixels, OutputFormat::Jpeg, 95, &|| false).unwrap();
    let decoded = Pixels::decode(&jpeg).unwrap();
    assert_eq!(
        (
            decoded.width,
            decoded.height,
            decoded.bits,
            decoded.channels
        ),
        (8, 8, 8, 3)
    );
    for (a, b) in decoded.data.iter().zip(&pixels.data) {
        assert!((a - b).abs() < 0.03);
    }
    let checks = Cell::new(0);
    assert!(
        encode_raster(&pixels, OutputFormat::Png, 95, &|| {
            checks.set(checks.get() + 1);
            checks.get() > 2
        })
        .is_err()
    );
    assert!(
        checks.get() < 100,
        "writer must propagate cancellation rather than retrying forever"
    );
}

#[test]
fn psd_container_streams_named_maps_and_keeps_16bit_layers_in_lr16_block() {
    use texture_workshop::asset::export::psd::write_psd;
    let set = evaluated();
    let mut definitions = OutputTemplate::default().outputs;
    definitions.retain(|d| d.id == "base_color" || d.id == "normal");
    definitions[0].label = "颜色 / Base color".into();
    for depth in [8, 16] {
        let mut bytes = Vec::new();
        write_psd(&mut bytes, &set, &definitions, depth, &|| false).unwrap();
        assert_eq!(&bytes[..4], b"8BPS");
        assert_eq!(u16::from_be_bytes(bytes[12..14].try_into().unwrap()), 4);
        assert_eq!(
            u16::from_be_bytes(bytes[22..24].try_into().unwrap()),
            depth as u16
        );
        let mask_length = u32::from_be_bytes(bytes[34..38].try_into().unwrap()) as usize;
        let composite = 38 + mask_length;
        assert_eq!(&bytes[composite..composite + 2], &[0, 0]);
        let planes = &bytes[composite + 2..];
        assert_eq!(planes.len(), 8 * 4 * (depth as usize / 8));
        let expected = (0.1f32 * if depth == 16 { 65535. } else { 255. }).round() as u16;
        let actual = if depth == 16 {
            u16::from_be_bytes(planes[..2].try_into().unwrap())
        } else {
            planes[0] as u16
        };
        assert_eq!(actual, expected);
        if depth == 16 {
            assert!(bytes.windows(4).any(|v| v == b"Lr16"));
        }
        assert!(bytes.windows(4).any(|v| v == b"luni"));
        assert!(bytes.windows(4).any(|v| v == b"lyid"));
    }
    let mut bytes = Vec::new();
    let height = OutputTemplate::default()
        .outputs
        .into_iter()
        .find(|d| d.id == "height")
        .unwrap();
    assert!(write_psd(&mut bytes, &set, &[height], 8, &|| false).is_err());
    assert!(bytes.is_empty());
    assert!(write_psd(&mut bytes, &set, &definitions, 16, &|| true).is_err());
    assert!(bytes.is_empty());
}

#[test]
fn padding_uses_material_uv_coverage_and_preserves_aligned_interior_and_shared_inputs() {
    use texture_workshop::asset::{
        AssetProject,
        export::padding::{apply_padding, uv_coverage},
        mesh,
    };
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt .5 0\nvt 0 .5\nvt .5 1\nvt 1 1\nvt 1 .5\nusemtl lower\nf 1/1 2/2 3/3\nusemtl upper\nf 1/4 2/5 3/6\n","corners").unwrap();
    let project = AssetProject::new(mesh, [4, 4]).unwrap();
    let coverage = uv_coverage(&project, project.texture_sets[0].id, [4, 4], &|| false).unwrap();
    assert_eq!(
        coverage
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.then_some(i))
            .collect::<Vec<_>>(),
        vec![8, 12, 13]
    );
    let upper = uv_coverage(&project, project.texture_sets[1].id, [4, 4], &|| false).unwrap();
    assert_eq!(
        upper
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.then_some(i))
            .collect::<Vec<_>>(),
        vec![2, 3, 7]
    );
    let disabled =
        nearest_sources([4, 4], &coverage, PaddingSettings::default(), &|| false).unwrap();
    assert!(
        disabled
            .iter()
            .enumerate()
            .all(|(i, v)| *v == coverage[i].then_some(i as u32))
    );
    let field = nearest_sources(
        [4, 4],
        &coverage,
        PaddingSettings {
            mode: PaddingMode::Dilate,
            width: 1,
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(field[0], None, "no wrapped top-border source");
    let mut set = EvaluatedSet {
        texture_set_id: 1,
        resolution: [4, 4],
        maps: Channel::ALL
            .into_iter()
            .map(|channel| {
                let data = (0..16)
                    .flat_map(|i| {
                        if channel == Channel::Height {
                            [-0.002 + i as f32 * 0.0001; 4]
                        } else {
                            [i as f32 / 16., 0.2, 0.8, 0.]
                        }
                    })
                    .collect();
                (channel, Arc::new(small_pixels(4, 4, 4, data)))
            })
            .collect(),
    };
    let original = set.maps.clone();
    apply_padding(&mut set, &field, &|| false).unwrap();
    for channel in Channel::ALL {
        for (i, source) in field.iter().enumerate() {
            let source = source.map_or(i, |v| v as usize);
            assert_eq!(
                set.maps[&channel].pixel(i % 4, i / 4),
                original[&channel].pixel(source % 4, source / 4)
            );
        }
        assert_eq!(
            original[&channel].pixel(0, 0)[0],
            if channel == Channel::Height {
                -0.002
            } else {
                0.
            }
        );
    }
    let before = set.maps.clone();
    let mut invalid = field;
    invalid[0] = Some(99);
    assert!(apply_padding(&mut set, &invalid, &|| false).is_err());
    for channel in Channel::ALL {
        assert!(Arc::ptr_eq(&before[&channel], &set.maps[&channel]));
    }
}

#[test]
fn delivery_plan_resolves_custom_keys_names_formats_and_rejects_collisions_before_work() {
    use texture_workshop::asset::{
        AssetProject,
        export::{ExportOptions, ExportSelection, template::OutputFormat},
        mesh,
    };
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "Part / A",
    )
    .unwrap();
    let project = AssetProject::new(mesh, [16, 8]).unwrap();
    let id = project.texture_sets[0].id;
    let mut template = OutputTemplate::default();
    template.filename = "{set_id}_{map}_{width}x{height}".into();
    template
        .outputs
        .retain(|o| o.id == "base_color" || o.id == "height");
    template.outputs[0].id = "albedo".into();
    let selection: ExportSelection = serde_json::from_value(serde_json::json!({
        "template":template,"format":"tiff","maps":["albedo","height"],
        "set_overrides":[{"texture_set_id":id,"resolution":[8,4],"bit_depth":16}]
    }))
    .unwrap();
    let options = ExportOptions {
        resolution: None,
        preset: "standard",
        bit_depth: 8,
        selection: &selection,
    };
    let plan = options.plan(&project).unwrap();
    assert_eq!(plan[0].outputs[0].filename, format!("{id}_albedo_8x4.tif"));
    assert_eq!(plan[0].outputs[0].format, OutputFormat::Tiff);
    assert_eq!(plan[0].outputs[1].bit_depth, 16);
    let mut bad = selection.clone();
    bad.maps = Some(vec!["typo".into()]);
    assert!(
        ExportOptions {
            selection: &bad,
            ..options
        }
        .plan(&project)
        .is_err()
    );
    let mut bad = selection.clone();
    bad.template.as_mut().unwrap().filename = "same".into();
    assert!(
        ExportOptions {
            selection: &bad,
            ..options
        }
        .plan(&project)
        .is_err()
    );
    let mut bad = selection.clone();
    bad.format = OutputFormat::Psd;
    assert!(
        ExportOptions {
            preset: "unity_urp_lit",
            selection: &bad,
            ..options
        }
        .plan(&project)
        .is_err()
    );
}

#[test]
fn shared_codecs_keep_height_and_alpha_lossless_but_explicit_incompatibilities_fail() {
    use texture_workshop::asset::{
        AssetProject,
        export::{ExportOptions, ExportSelection, template::OutputFormat},
        mesh,
    };
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "part",
    )
    .unwrap();
    let project = AssetProject::new(mesh, [4, 2]).unwrap();
    for format in [OutputFormat::Tga, OutputFormat::Jpeg] {
        let selection = ExportSelection {
            format,
            ..Default::default()
        };
        let options = ExportOptions {
            resolution: None,
            preset: "standard",
            bit_depth: 8,
            selection: &selection,
        };
        let plan = options.plan(&project).unwrap();
        for output in &plan[0].outputs {
            let expected = if output.definition.has_height()
                || (format == OutputFormat::Jpeg && output.definition.channels.len() == 4)
            {
                OutputFormat::Png
            } else {
                format
            };
            assert_eq!(output.format, expected);
        }
        let mut explicit = selection.clone();
        let mut template = OutputTemplate::default();
        template.outputs.retain(|o| o.id == "height");
        template.outputs[0].format = Some(format);
        explicit.template = Some(template);
        assert!(
            ExportOptions {
                selection: &explicit,
                ..options
            }
            .plan(&project)
            .is_err()
        );
    }
}

#[test]
fn delivery_transparency_follows_exported_base_color_alpha_not_an_omitted_channel() {
    use texture_workshop::{
        asset::{
            AssetProject,
            export::{ExportOptions, ExportSelection, delivery::write_set},
            mesh,
        },
        jobs::JobControl,
    };
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "part",
    )
    .unwrap();
    let project = AssetProject::new(mesh, [4, 2]).unwrap();
    let folder = std::env::temp_dir().join(format!("tw-delivery-alpha-{}", std::process::id()));
    assert!(!folder.exists());
    for (alpha, expected) in [(None, false), (Some(1.), false), (Some(0.4), true)] {
        let mut template = OutputTemplate::default();
        template.outputs.retain(|o| o.id == "base_color");
        template.outputs[0].channels.truncate(3);
        if let Some(value) = alpha {
            template.outputs[0]
                .channels
                .push(Component::Constant { value });
        }
        let selection = ExportSelection {
            template: Some(template),
            ..Default::default()
        };
        let options = ExportOptions {
            resolution: None,
            preset: "standard",
            bit_depth: 8,
            selection: &selection,
        };
        let plan = options.plan(&project).unwrap();
        let mut set = evaluated();
        Arc::make_mut(set.maps.get_mut(&Channel::Opacity).unwrap())
            .data
            .fill(0.2);
        std::fs::create_dir(&folder).unwrap();
        let written = write_set(
            &project,
            set,
            &plan[0],
            &folder,
            false,
            &JobControl::default(),
        )
        .unwrap();
        assert_eq!(written.transparent, expected, "alpha {alpha:?}");
        let decoded = decode_small(&std::fs::read(folder.join("base_color.png")).unwrap());
        assert_eq!((decoded.width, decoded.height), (4, 2));
        assert_eq!(decoded.channels, if alpha.is_some() { 4 } else { 3 });
        if let Some(alpha) = alpha {
            assert!((decoded.pixel(0, 0)[3] - alpha).abs() <= 1. / 255.);
        }
        std::fs::remove_file(folder.join("base_color.png")).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }
}
