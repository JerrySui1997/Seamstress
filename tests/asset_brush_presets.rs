use serde_json::json;
use texture_workshop::{
    asset::Brush,
    asset::brush_presets::{self, BrushToolSettings},
};

fn folder() -> std::path::PathBuf {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let root = std::env::temp_dir().join(format!("tw-brush-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&root).unwrap();
    root
}

fn rejected_alpha_payload(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let root = folder();
    let saved = brush_presets::save(
        &root,
        "Decoder bounds",
        &[],
        &BrushToolSettings::default(),
        None,
        &|| false,
    )
    .unwrap();
    let pack = std::path::Path::new(saved["path"].as_str().unwrap());
    let file = pack.join("preset.json");
    let mut preset: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let digest = format!("{:x}", Sha256::digest(bytes));
    let name = format!("resources/{digest}.img");
    std::fs::create_dir(pack.join("resources")).unwrap();
    std::fs::write(pack.join(&name), bytes).unwrap();
    preset["alpha"] = json!({"file":name,"sha256":digest,"encoded_bytes":bytes.len(),"semantics":"linear_coverage"});
    let encoded = serde_json::to_vec(&preset).unwrap();
    let checksum = format!("{:x}", Sha256::digest(&encoded));
    std::fs::write(&file, encoded).unwrap();
    let error = match brush_presets::prepare_apply(
        &root,
        &json!({"id":saved["id"],"preset_sha256":checksum}),
        &|| false,
    ) {
        Ok(_) => panic!("Invalid alpha payload was accepted"),
        Err(error) => error,
    };
    std::fs::remove_dir_all(root).unwrap();
    error
}

#[test]
fn oversized_png_header_is_rejected_before_allocating_declared_pixels() {
    let mut png = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![1.; 64])
        .unwrap()
        .png()
        .unwrap();
    png[16..20].copy_from_slice(&8000u32.to_be_bytes());
    png[20..24].copy_from_slice(&5001u32.to_be_bytes());
    // Recompute IHDR CRC so the fixture reaches dimensions validation.
    let mut crc = u32::MAX;
    for byte in &png[12..29] {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ ((0u32.wrapping_sub(crc & 1)) & 0xedb88320);
        }
    }
    png[29..33].copy_from_slice(&(!crc).to_be_bytes());
    assert!(png.len() < 1024);
    assert!(rejected_alpha_payload(&png).contains("40 million pixels"));
}

#[test]
fn floating_point_tiff_and_truncated_png_are_rejected_as_alpha_inputs() {
    let float = image::DynamicImage::ImageRgb32F(image::Rgb32FImage::from_pixel(
        8,
        8,
        image::Rgb([0.1, 0.2, 0.3]),
    ));
    let mut tiff = std::io::Cursor::new(Vec::new());
    float.write_to(&mut tiff, image::ImageFormat::Tiff).unwrap();
    assert!(rejected_alpha_payload(tiff.get_ref()).contains("Floating-point image inputs"));
    let mut png = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![1.; 64])
        .unwrap()
        .png()
        .unwrap();
    png.truncate(40);
    assert!(!rejected_alpha_payload(&png).is_empty());
}

#[test]
fn preset_json_accepts_exact_bound_and_rejects_one_overflow_byte() {
    let root = folder();
    let saved = brush_presets::save(
        &root,
        "JSON boundary",
        &[],
        &BrushToolSettings::default(),
        None,
        &|| false,
    )
    .unwrap();
    let file = std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes.resize(65536, b' ');
    std::fs::write(&file, &bytes).unwrap();
    assert!(brush_presets::query(&root, "get", &json!({"id":saved["id"]}), &|| false).is_ok());
    bytes.push(b' ');
    std::fs::write(&file, &bytes).unwrap();
    assert!(
        brush_presets::query(&root, "get", &json!({"id":saved["id"]}), &|| false)
            .unwrap_err()
            .contains("size limit")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn portable_required_settings_reject_omissions_while_legacy_projects_keep_defaults() {
    let settings = serde_json::to_value(BrushToolSettings::default()).unwrap();
    let mut missing_alpha = settings.clone();
    missing_alpha["brush"]
        .as_object_mut()
        .unwrap()
        .remove("alpha");
    assert!(serde_json::from_value::<Brush>(missing_alpha["brush"].clone()).is_ok());
    assert!(
        serde_json::from_value::<BrushToolSettings>(missing_alpha).is_err(),
        "portable brush alpha is required even when null"
    );
    for field in ["same_component", "normal_min_dot", "depth_radius"] {
        let mut missing = settings.clone();
        missing["surface_reach"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            serde_json::from_value::<texture_workshop::asset::SurfaceBrushReach>(
                missing["surface_reach"].clone()
            )
            .is_ok()
        );
        assert!(
            serde_json::from_value::<BrushToolSettings>(missing).is_err(),
            "portable reach requires {field}"
        );
    }
    let root = folder();
    let saved = brush_presets::save(
        &root,
        "Required envelope",
        &[],
        &BrushToolSettings::default(),
        None,
        &|| false,
    )
    .unwrap();
    let file = std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("alpha");
    std::fs::write(file, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(
        brush_presets::query(&root, "get", &json!({"id":saved["id"]}), &|| false).is_err(),
        "portable envelope alpha is required even when null"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copied_alpha_pack_preserves_png16_and_non_square_input() {
    use sha2::{Digest, Sha256};
    use texture_workshop::{asset::Resource, pixels::Pixels};
    let source = folder();
    let target = folder();
    let mut pixels = Pixels::new(16, 24, 1, (0..384).map(|i| i as f32 / 383.).collect()).unwrap();
    pixels.bits = 16;
    let bytes = pixels.png().unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let resource = Resource {
        name: "alpha".into(),
        sha256: digest.clone(),
        provenance: None,
        bytes: std::sync::Arc::new(bytes.clone()),
    };
    let mut settings = BrushToolSettings::default();
    settings.brush.alpha = Some(digest.clone());
    settings.brush.seed = 791;
    settings.brush.dynamics.position_jitter = 0.2;
    settings.surface_reach.depth_radius = 0.8;
    let saved =
        brush_presets::save(&source, "Rake", &[], &settings, Some(&resource), &|| false).unwrap();
    let from = std::path::Path::new(saved["path"].as_str().unwrap());
    let pack = target.join("copy");
    std::fs::create_dir(&pack).unwrap();
    std::fs::create_dir(pack.join("resources")).unwrap();
    for name in [
        "manifest.json".to_string(),
        "preset.json".to_string(),
        format!("resources/{digest}.img"),
    ] {
        std::fs::copy(from.join(&name), pack.join(name)).unwrap();
    }
    std::fs::remove_dir_all(&source).unwrap();
    let params = json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"],"root":"copy"});
    let loaded = brush_presets::prepare_apply(&target, &params, &|| false).unwrap();
    assert_eq!(loaded.settings, settings);
    assert_eq!(loaded.resource.unwrap().bytes.as_ref(), &bytes);
    let decoded = Pixels::decode(&bytes).unwrap();
    assert_eq!((decoded.width, decoded.height, decoded.bits), (16, 24, 16));
    assert!(texture_workshop::library::selected_image(&target, &params).is_err());
    std::fs::remove_file(pack.join(format!("resources/{digest}.img"))).unwrap();
    assert_eq!(
        brush_presets::query(&target, "get", &params, &|| false).unwrap()["available"],
        false
    );
    assert!(brush_presets::prepare_apply(&target, &params, &|| false).is_err());
    std::fs::remove_dir_all(target).unwrap();
}

#[test]
fn corrupt_pack_reuse_preserves_unknown_files_and_cancel_publishes_nothing() {
    let root = folder();
    let settings = BrushToolSettings::default();
    assert!(brush_presets::save(&root, "cancel", &[], &settings, None, &|| true).is_err());
    assert!(!root.join(".texture-workshop").exists());
    let saved = brush_presets::save(&root, "round", &[], &settings, None, &|| false).unwrap();
    let extra = std::path::Path::new(saved["path"].as_str().unwrap()).join("user.txt");
    std::fs::write(&extra, b"keep").unwrap();
    assert!(brush_presets::save(&root, "round", &[], &settings, None, &|| false).is_err());
    assert_eq!(std::fs::read(extra).unwrap(), b"keep");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cancellation_at_each_storage_stage_never_exposes_partial_pack() {
    for stop in 1..18 {
        let root = folder();
        let calls = std::cell::Cell::new(0);
        let result = brush_presets::save(
            &root,
            "cancel",
            &[],
            &BrushToolSettings::default(),
            None,
            &|| {
                calls.set(calls.get() + 1);
                calls.get() >= stop
            },
        );
        let list = brush_presets::query(&root, "list", &json!({"root":"."}), &|| false).unwrap();
        if result.is_err() {
            assert_eq!(list["total"], 0, "stage {stop}");
            let retry = brush_presets::save(
                &root,
                "cancel",
                &[],
                &BrushToolSettings::default(),
                None,
                &|| false,
            );
            assert!(
                retry.is_ok(),
                "identical retry after cancellation stage {stop}: {retry:?}"
            );
        } else {
            assert_eq!(list["total"], 1, "stage {stop}");
        }
        if root.join(".texture-workshop").exists() {
            assert!(
                std::fs::read_dir(root.join(".texture-workshop"))
                    .unwrap()
                    .all(|e| !e
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".brush-staging"))
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn cancelled_alpha_publication_allows_identical_retry_and_removes_owned_staging() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let bytes = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![1.; 64])
        .unwrap()
        .png()
        .unwrap();
    let resource = texture_workshop::asset::Resource {
        name: "alpha".into(),
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        provenance: None,
        bytes: Arc::new(bytes),
    };
    let mut settings = BrushToolSettings::default();
    settings.brush.alpha = Some(resource.sha256.clone());
    for stop in 1..24 {
        let root = folder();
        let calls = std::cell::Cell::new(0);
        let saved = brush_presets::save(&root, "alpha", &[], &settings, Some(&resource), &|| {
            calls.set(calls.get() + 1);
            calls.get() >= stop
        });
        if saved.is_err() {
            let list =
                brush_presets::query(&root, "list", &json!({"root":"."}), &|| false).unwrap();
            assert_eq!(list["total"], 0, "stage {stop}");
        }
        let retry = brush_presets::save(&root, "alpha", &[], &settings, Some(&resource), &|| false);
        assert!(
            retry.is_ok(),
            "identical alpha retry at stage {stop}: {retry:?}"
        );
        assert!(
            std::fs::read_dir(root.join(".texture-workshop"))
                .unwrap()
                .all(|entry| !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".brush-staging"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn source_alpha_identity_and_minimum_dimension_are_checked_before_publication() {
    use sha2::{Digest, Sha256};
    use texture_workshop::asset::Resource;
    let root = folder();
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(image::GrayImage::new(7, 8))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let bytes = bytes.into_inner();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let resource = Resource {
        name: "small".into(),
        sha256: digest.clone(),
        provenance: None,
        bytes: std::sync::Arc::new(bytes),
    };
    let mut settings = BrushToolSettings::default();
    settings.brush.alpha = Some(digest);
    assert!(
        brush_presets::save(&root, "small", &[], &settings, Some(&resource), &|| false).is_err()
    );
    settings.brush.alpha = Some("0".repeat(64));
    assert!(
        brush_presets::save(&root, "corrupt", &[], &settings, Some(&resource), &|| false).is_err()
    );
    assert!(!root.join(".texture-workshop").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn malformed_presets_and_changed_review_checksum_are_rejected() {
    let root = folder();
    let settings = BrushToolSettings::default();
    let saved = brush_presets::save(&root, "round", &[], &settings, None, &|| false).unwrap();
    let params = json!({"id":saved["id"],"preset_sha256":"0".repeat(64)});
    assert!(brush_presets::prepare_apply(&root, &params, &|| false).is_err());
    let file = std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json");
    let original: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for (field, value) in [("version", json!(2)), ("unexpected", json!(1))] {
        let mut bad = original.clone();
        bad[field] = value;
        std::fs::write(&file, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(brush_presets::query(&root, "get", &params, &|| false).is_err());
    }
    std::fs::write(&file, vec![b' '; 65537]).unwrap();
    assert!(brush_presets::query(&root, "get", &params, &|| false).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn normalized_float_zero_and_tag_order_have_identical_pack_bytes() {
    let first = folder();
    let second = folder();
    let settings = BrushToolSettings::default();
    let mut negative = settings.clone();
    negative.brush.angle = -0.;
    negative.brush.dynamics.position_jitter = -0.;
    let a = brush_presets::save(
        &first,
        "round",
        &["b".into(), "a".into()],
        &settings,
        None,
        &|| false,
    )
    .unwrap();
    let b = brush_presets::save(
        &second,
        "round",
        &["a".into(), "b".into(), "a".into()],
        &negative,
        None,
        &|| false,
    )
    .unwrap();
    assert_eq!(a["id"], b["id"]);
    for file in ["preset.json", "manifest.json"] {
        assert_eq!(
            std::fs::read(std::path::Path::new(a["path"].as_str().unwrap()).join(file)).unwrap(),
            std::fs::read(std::path::Path::new(b["path"].as_str().unwrap()).join(file)).unwrap()
        );
    }
    std::fs::remove_dir_all(first).unwrap();
    std::fs::remove_dir_all(second).unwrap();
}

#[test]
fn portable_settings_reject_unknown_brush_fields_without_tightening_legacy_brush() {
    let mut value = serde_json::to_value(BrushToolSettings::default()).unwrap();
    assert!(serde_json::from_value::<BrushToolSettings>(value.clone()).is_ok());
    value["brush"]["unimplemented_alignment"] = json!(true);
    assert!(serde_json::from_value::<Brush>(value["brush"].clone()).is_ok());
    assert!(serde_json::from_value::<BrushToolSettings>(value).is_err());
}

#[test]
fn identical_reuse_rejects_foreign_root_entry_created_during_leaf_verification() {
    reuse_rejects_foreign_entry_during_verification(false);
}

#[test]
fn identical_reuse_rejects_foreign_resource_entry_created_during_leaf_verification() {
    reuse_rejects_foreign_entry_during_verification(true);
}

fn reuse_rejects_foreign_entry_during_verification(nested: bool) {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let bytes = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![1.; 64])
        .unwrap()
        .png()
        .unwrap();
    let resource = texture_workshop::asset::Resource {
        name: "alpha".into(),
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        provenance: None,
        bytes: Arc::new(bytes),
    };
    {
        let root = folder();
        let mut settings = BrushToolSettings::default();
        if nested {
            settings.brush.alpha = Some(resource.sha256.clone());
        }
        let saved = brush_presets::save(&root, "Reuse", &[], &settings, Some(&resource), &|| false)
            .unwrap();
        let pack = std::path::PathBuf::from(saved["path"].as_str().unwrap());
        let foreign = if nested {
            pack.join("resources/foreign.txt")
        } else {
            pack.join("foreign.txt")
        };
        let calls = std::cell::Cell::new(0);
        let reused = brush_presets::save(&root, "Reuse", &[], &settings, Some(&resource), &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                std::fs::write(&foreign, b"foreign sentinel").unwrap();
            }
            false
        });
        assert!(calls.get() >= 2);
        assert_eq!(std::fs::read(&foreign).unwrap(), b"foreign sentinel");
        std::fs::remove_dir_all(root).unwrap();
        assert!(
            reused.is_err(),
            "Foreign entry introduced during verification accepted: {reused:?}"
        );
    }
}

#[test]
fn invalid_scalar_dynamics_and_reach_keep_live_domain_bounds() {
    let settings = BrushToolSettings::default();
    for radius in [0.0, 8192.1, f32::INFINITY] {
        let mut bad = settings.clone();
        bad.brush.radius = radius;
        assert!(bad.validate().is_err());
    }
    let mut edge = settings.clone();
    edge.brush.radius = 8192.;
    edge.brush.spacing = 4.;
    edge.surface_reach.normal_min_dot = -1.;
    edge.surface_reach.depth_radius = 8.;
    assert!(edge.validate().is_ok());
    let mut bad = settings.clone();
    bad.brush.dynamics.size_pressure.exponent = 8.1;
    assert!(bad.validate().is_err());
    bad = settings;
    bad.surface_reach.normal_min_dot = 1.;
    assert!(bad.validate().is_err());
    let mut nested = serde_json::to_value(&bad).unwrap();
    nested["brush"]["dynamics"] = json!({"size_pressure":{"unknown":1}});
    assert!(serde_json::from_value::<BrushToolSettings>(nested).is_err());
}

#[cfg(windows)]
#[test]
fn managed_directory_link_is_rejected_and_outside_files_are_preserved() {
    let root = folder();
    let outside = folder();
    std::fs::write(outside.join("sentinel.txt"), b"unchanged").unwrap();
    std::fs::create_dir(root.join(".texture-workshop")).unwrap();
    let link = root.join(".texture-workshop/brush-presets");
    if let Err(error) = std::os::windows::fs::symlink_dir(&outside, &link) {
        eprintln!("Symlink fixture unavailable: {error}");
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
        return;
    }
    assert!(
        brush_presets::save(
            &root,
            "round",
            &[],
            &BrushToolSettings::default(),
            None,
            &|| false
        )
        .is_err()
    );
    assert_eq!(
        std::fs::read(outside.join("sentinel.txt")).unwrap(),
        b"unchanged"
    );
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    std::fs::remove_dir(link).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn alpha_descriptor_paths_sizes_hashes_and_invalid_images_fail_closed() {
    use sha2::{Digest, Sha256};
    let root = folder();
    let settings = BrushToolSettings::default();
    let saved = brush_presets::save(&root, "round", &[], &settings, None, &|| false).unwrap();
    let pack = std::path::Path::new(saved["path"].as_str().unwrap());
    let file = pack.join("preset.json");
    let original: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for path in [
        "../outside.img",
        "/outside.img",
        "C:/outside.img",
        "a\\b",
        "x:stream",
        "resources//x",
        "./x",
    ] {
        let mut bad = original.clone();
        bad["alpha"] = json!({"file":path,"sha256":"0".repeat(64),"encoded_bytes":5,"semantics":"linear_coverage"});
        std::fs::write(&file, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(brush_presets::query(&root, "get", &json!({"id":saved["id"]}), &|| false).is_err());
    }
    let bytes = b"invalid image";
    let digest = format!("{:x}", Sha256::digest(bytes));
    std::fs::create_dir(pack.join("resources")).unwrap();
    std::fs::write(pack.join(format!("resources/{digest}.img")), bytes).unwrap();
    for declared in [bytes.len(), bytes.len() + 1, 128 * 1024 * 1024 + 1] {
        let mut bad = original.clone();
        bad["alpha"] = json!({"file":format!("resources/{digest}.img"),"sha256":digest,"encoded_bytes":declared,"semantics":"linear_coverage"});
        let encoded = serde_json::to_vec(&bad).unwrap();
        let checksum = format!("{:x}", Sha256::digest(&encoded));
        std::fs::write(&file, encoded).unwrap();
        assert!(
            brush_presets::prepare_apply(
                &root,
                &json!({"id":saved["id"],"preset_sha256":checksum}),
                &|| false
            )
            .is_err()
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn canonical_round_brush_pack_is_reused_and_discovered() {
    let root = std::env::temp_dir().join(format!("tw-preset-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let settings = BrushToolSettings::default();
    let first =
        brush_presets::save(&root, "Round", &["mark".into()], &settings, None, &|| false).unwrap();
    let second =
        brush_presets::save(&root, "Round", &["mark".into()], &settings, None, &|| false).unwrap();
    assert_eq!(first["id"], second["id"]);
    assert_eq!(second["reused"], true);
    let params = json!({"id":first["id"],"preset_sha256":first["preset_sha256"]});
    let loaded = brush_presets::prepare_apply(&root, &params, &|| false).unwrap();
    assert_eq!(loaded.settings, settings);
    assert!(loaded.resource.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn explicit_settings_are_a_strict_portable_union() {
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    let legacy = BrushToolSettings::default();
    let legacy_wire = serde_json::to_value(&legacy).unwrap();
    assert_eq!(legacy_wire.as_object().unwrap().len(), 2);
    assert_eq!(legacy.envelope_version(), 1);
    let mut explicit = legacy.clone();
    explicit.footprint = BrushFootprint::Mesh {
        sizing: texture_workshop::asset::BrushSizing::Object,
        alignment: BrushAlignmentMode::FixedPlane,
    };
    explicit.brush.radius = 0.001;
    explicit.validate().unwrap();
    let wire = serde_json::to_value(&explicit).unwrap();
    assert_eq!(wire["alignment"], json!({"type":"fixed_plane"}));
    assert_eq!(wire["sizing"], json!({"units":"object"}));
    assert_eq!(
        serde_json::from_value::<BrushToolSettings>(wire.clone()).unwrap(),
        explicit
    );
    assert_eq!(explicit.envelope_version(), 2);
    for field in ["alignment", "sizing"] {
        let mut partial = wire.clone();
        partial.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<BrushToolSettings>(partial).is_err());
        let mut null = wire.clone();
        null[field] = json!(null);
        assert!(serde_json::from_value::<BrushToolSettings>(null).is_err());
    }
    let mut captured = wire.clone();
    captured["alignment"]["frame"] = json!({});
    assert!(serde_json::from_value::<BrushToolSettings>(captured).is_err());
    let mut invalid_units = wire;
    invalid_units["sizing"]["units"] = json!("unknown");
    assert!(serde_json::from_value::<BrushToolSettings>(invalid_units).is_err());
    let mut invalid_legacy = legacy;
    invalid_legacy.brush.radius = 0.001;
    assert!(invalid_legacy.validate().is_err());
}

#[test]
fn explicit_pack_roundtrip_uses_envelope_two_and_preserves_metres() {
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    let root = folder();
    let mut settings = BrushToolSettings::default();
    settings.footprint = BrushFootprint::Mesh {
        sizing: texture_workshop::asset::BrushSizing::Object,
        alignment: BrushAlignmentMode::CameraPlane,
    };
    settings.brush.radius = 0.001;
    let saved =
        brush_presets::save(&root, "Object brush", &[], &settings, None, &|| false).unwrap();
    let file = std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json");
    let envelope: serde_json::Value =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(envelope["version"], 2);
    let prepared = brush_presets::prepare_apply(
        &root,
        &json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),
        &|| false,
    )
    .unwrap();
    assert_eq!(prepared.settings, settings);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn envelope_version_must_match_settings_shape() {
    use sha2::{Digest, Sha256};
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    for explicit in [false, true] {
        let root = folder();
        let mut settings = BrushToolSettings::default();
        if explicit {
            settings.footprint = BrushFootprint::Mesh {
                sizing: texture_workshop::asset::BrushSizing::Object,
                alignment: BrushAlignmentMode::TangentPlane,
            };
            settings.brush.radius = 0.001;
        }
        let saved = brush_presets::save(&root, "Version", &[], &settings, None, &|| false).unwrap();
        let file = std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json");
        let original: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        for version in [if explicit { 1 } else { 2 }, 0, 3] {
            let mut changed = original.clone();
            changed["version"] = json!(version);
            let bytes = serde_json::to_vec(&changed).unwrap();
            let hash = format!("{:x}", Sha256::digest(&bytes));
            std::fs::write(&file, bytes).unwrap();
            assert!(
                brush_presets::prepare_apply(
                    &root,
                    &json!({"id":saved["id"],"preset_sha256":hash}),
                    &|| false
                )
                .is_err()
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn frozen_b15_v1_pack_retains_exact_canonical_bytes_and_hash() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let golden = include_bytes!("fixtures/brush_preset_v1/preset.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(golden)),
        "81be58918e95acd21cb559412254e6c9b196c53b553f6b8337cd12267a00b050"
    );
    let envelope: serde_json::Value = serde_json::from_slice(golden).unwrap();
    let mut settings: BrushToolSettings =
        serde_json::from_value(envelope["settings"].clone()).unwrap();
    let bytes = include_bytes!("fixtures/brush_preset_v1/alpha16.png").to_vec();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(
        hash,
        "530a4c9a97da752d62b680d6a372301eec06754724b300d8cd020e9725efe9fc"
    );
    settings.brush.alpha = Some(hash.clone());
    let resource = texture_workshop::asset::Resource {
        name: "Agent rake".into(),
        sha256: hash,
        bytes: Arc::new(bytes),
        provenance: None,
    };
    let root = folder();
    let saved = brush_presets::save(
        &root,
        "Agent rake",
        &["rake".into(), "agent".into()],
        &settings,
        Some(&resource),
        &|| false,
    )
    .unwrap();
    let actual =
        std::fs::read(std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json"))
            .unwrap();
    assert_eq!(actual, golden);
    assert_eq!(
        saved["preset_sha256"],
        "81be58918e95acd21cb559412254e6c9b196c53b553f6b8337cd12267a00b050"
    );
    let loaded = brush_presets::prepare_apply(
        &root,
        &json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),
        &|| false,
    )
    .unwrap();
    assert_eq!(loaded.settings, settings);
    assert_eq!(loaded.resource.unwrap().bytes, resource.bytes);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn frozen_object_v2_pack_preserves_exact_bytes() {
    let golden = include_bytes!("fixtures/brush_preset_v2_object/preset.json");
    let envelope: serde_json::Value = serde_json::from_slice(golden).unwrap();
    let settings: BrushToolSettings = serde_json::from_value(envelope["settings"].clone()).unwrap();
    let root = folder();
    let saved =
        brush_presets::save(&root, "World circle", &[], &settings, None, &|| false).unwrap();
    let actual =
        std::fs::read(std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json"))
            .unwrap();
    assert_eq!(actual, golden);
    assert_eq!(
        saved["preset_sha256"],
        "8efc8d114b8c1ce19a5e5f95ea9055bc46f471c398277bfa88d9037223252d5a"
    );
}

#[test]
fn new_unit_portable_settings_roundtrip_and_enforce_radius_bounds() {
    use texture_workshop::asset::{
        BrushSizing,
        brush_presets::{BrushAlignmentMode, BrushFootprint},
    };
    for units in [BrushSizing::Viewport, BrushSizing::Texture] {
        let mut settings = BrushToolSettings::default();
        settings.footprint = BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::FixedPlane,
            sizing: units,
        };
        for radius in [0.01, 16., 8192.] {
            settings.brush.radius = radius;
            settings.validate().unwrap();
            let wire = serde_json::to_value(&settings).unwrap();
            assert_eq!(wire.as_object().unwrap().len(), 4);
            assert_eq!(wire["alignment"], serde_json::json!({"type":"fixed_plane"}));
            assert_eq!(
                serde_json::from_value::<BrushToolSettings>(wire).unwrap(),
                settings
            );
        }
        settings.brush.radius = 0.001;
        assert!(settings.validate().is_err());
        settings.brush.radius = 16.;
        let root = folder();
        let saved =
            brush_presets::save(&root, "Sized brush", &[], &settings, None, &|| false).unwrap();
        let prepared = brush_presets::prepare_apply(
            &root,
            &serde_json::json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),
            &|| false,
        )
        .unwrap();
        assert_eq!(prepared.settings, settings);
    }
}

#[test]
fn procedural_and_particle_v4_presets_roundtrip_without_changing_legacy_envelopes() {
    use texture_workshop::asset::{particles::ParticleSettings, procedural_alpha::AlphaGraph};
    let root = folder();
    let mut settings = BrushToolSettings::default();
    assert_eq!(settings.envelope_version(), 1);
    settings.brush.procedural_alpha = Some(AlphaGraph::grain(97));
    settings.particles = Some(ParticleSettings {
        seed: 42,
        count: 5,
        ..Default::default()
    });
    let saved =
        brush_presets::save(&root, "Procedural flow", &[], &settings, None, &|| false).unwrap();
    let file = std::path::Path::new(saved["path"].as_str().unwrap()).join("preset.json");
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(json["version"], 4);
    let loaded = brush_presets::prepare_apply(
        &root,
        &json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),
        &|| false,
    )
    .unwrap();
    assert_eq!(loaded.settings, settings);
    for input in [
        include_bytes!("fixtures/brush_preset_v1/preset.json").as_slice(),
        include_bytes!("fixtures/brush_preset_v2_object/preset.json").as_slice(),
    ] {
        let original: serde_json::Value = serde_json::from_slice(input).unwrap();
        let legacy: BrushToolSettings =
            serde_json::from_value(original["settings"].clone()).unwrap();
        assert_eq!(serde_json::to_value(&legacy).unwrap(), original["settings"]);
        assert!(legacy.particles.is_none() && legacy.brush.procedural_alpha.is_none());
    }
    std::fs::remove_dir_all(root).unwrap();
}
