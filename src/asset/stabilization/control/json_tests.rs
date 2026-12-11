//! Independent admission fixtures. Held permits reduce available preparation
//! capacity without allocating the represented bytes. Archive-owned resources
//! and metadata deliberately do not share that preparation ledger.
use super::super::{InputPoint, PREPARATION_BYTES, SurfaceDab, UvDab};
use super::{Counters, ScratchBudget, ScratchPermit, json};
use crate::{asset, document::Document};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    io::{Cursor, Write},
    mem::size_of,
    sync::Arc,
};

fn headroom(bytes: usize) -> (ScratchBudget, ScratchPermit, usize) {
    let budget = ScratchBudget::default();
    let baseline = PREPARATION_BYTES - bytes;
    let held = budget.reserve(baseline).unwrap();
    (budget, held, baseline)
}

fn envelope(path: &str, mask: bool) -> Vec<u8> {
    let container = if mask { "mask" } else { "operation" };
    format!(r#"{{"document":{{"asset":{{"texture_sets":[{{"layers":[{{"{container}":{{"strokes":[{{"path":{path}}}]}}}}]}}]}}}}}}"#).into_bytes()
}

#[test]
fn exact_string_peak_admits_and_one_byte_less_rejects_without_leaking() {
    // 257 ASCII characters require a 512-byte parser scratch reservation;
    // the retained root Value and owned String coexist with that reservation.
    let text = "x".repeat(257);
    let bytes = serde_json::to_vec(&text).unwrap();
    let peak = 512 + size_of::<Value>() + text.len();
    for available in [peak - 1, peak] {
        let (budget, held, baseline) = headroom(available);
        let result = json::parse_json(&bytes, &budget, &|| false);
        if available == peak {
            let (value, permit) = result.unwrap();
            assert_eq!(value.as_str(), Some(text.as_str()));
            assert_eq!(
                budget.retained_bytes() - baseline,
                size_of::<Value>() + text.len()
            );
            drop(value);
            drop(permit);
        } else {
            assert!(result.err().unwrap().contains("budget"));
        }
        assert_eq!(budget.retained_bytes(), baseline);
        drop(held);
        assert_eq!(budget.retained_bytes(), 0);
    }
}

#[test]
fn array_retained_capacity_counts_spare_slots_and_releases_on_error() {
    let budget = ScratchBudget::default();
    let bytes = b"[1,2,3,4,5]";
    let (value, permit) = json::parse_json(bytes, &budget, &|| false).unwrap();
    let values = value.as_array().unwrap();
    assert_eq!(values.len(), 5);
    assert!(values.capacity() >= values.len());
    let expected = size_of::<Value>() + values.capacity() * size_of::<Value>();
    assert_eq!(budget.retained_bytes(), expected);
    drop(value);
    drop(permit);
    assert_eq!(budget.retained_bytes(), 0);
    for invalid in [
        b"[1,2,3,4,5,".as_slice(),
        b"[1,2] trailing",
        b"{\"x\":[1,2],\"y\":",
    ] {
        assert!(json::parse_json(invalid, &budget, &|| false).is_err());
        assert_eq!(budget.retained_bytes(), 0);
    }
}

#[test]
fn rejected_permit_growth_keeps_the_previous_charge_and_allows_recovery() {
    let (budget, held, baseline) = headroom(32);
    let mut permit = budget.reserve(32).unwrap();
    assert!(permit.resize(33).is_err());
    assert_eq!(budget.retained_bytes(), baseline + 32);
    assert!(budget.reserve(usize::MAX).is_err());
    assert_eq!(budget.retained_bytes(), baseline + 32);
    permit.resize(7).unwrap();
    let recovered = budget.reserve(25).unwrap();
    assert_eq!(budget.retained_bytes(), PREPARATION_BYTES);
    drop(recovered);
    drop(permit);
    assert_eq!(budget.retained_bytes(), baseline);
    drop(held);
    assert_eq!(budget.retained_bytes(), 0);
}

#[test]
fn selective_archive_tag_order_and_paint_mask_routing_choose_the_correct_ledger() {
    for mask in [false, true] {
        for tag_first in [false, true] {
            for space in ["uv", "uv_stabilized", "surface_stabilized"] {
                let bulk = format!("[{}]", "0,".repeat(1023) + "0");
                let path = if tag_first {
                    format!(r#"{{"space":"{space}","dabs":{bulk}}}"#)
                } else {
                    format!(r#"{{"dabs":{bulk},"space":"{space}"}}"#)
                };
                let bytes = envelope(&path, mask);
                let (budget, held, baseline) = headroom(256);
                let result = json::archive_manifest(&bytes, &budget, &|| false);
                if space == "uv" {
                    let (value, json_capacity, typed_capacity) = result.unwrap();
                    assert_eq!(value, serde_json::from_slice::<Value>(&bytes).unwrap());
                    assert_eq!(budget.retained_bytes(), baseline);
                    drop((value, json_capacity, typed_capacity));
                } else {
                    assert!(
                        result.err().unwrap().contains("budget"),
                        "{space} mask={mask} first={tag_first}"
                    );
                }
                assert_eq!(budget.retained_bytes(), baseline);
                drop(held);
                assert_eq!(budget.retained_bytes(), 0);
            }
        }
    }
}

#[test]
fn selective_archive_reserves_typed_buffers_alongside_json_and_aggregates_paths() {
    for (space, dab_size) in [
        ("uv_stabilized", size_of::<UvDab>()),
        ("surface_stabilized", size_of::<SurfaceDab>()),
    ] {
        // These parser-level records exercise allocation ownership, not domain
        // validity. Domain-valid archive replay is covered separately below.
        let path =
            format!(r#"{{"space":"{space}","input":[0,1,2],"dabs":[0,1],"mesh_hash":"abc"}}"#);
        let bytes = envelope(&path, false);
        let budget = ScratchBudget::default();
        let (value, json_capacity, typed_capacity) =
            json::archive_manifest(&bytes, &budget, &|| false).unwrap();
        let retained = budget.retained_bytes();
        let expected_typed = 3 * size_of::<InputPoint>() + 2 * dab_size + 3;
        drop(json_capacity);
        assert_eq!(budget.retained_bytes(), expected_typed);
        assert!(retained > expected_typed);
        drop((value, typed_capacity));
        assert_eq!(budget.retained_bytes(), 0);

        // Two independent paths must use one ledger. One comfortably fits in
        // this headroom; two retained copies cannot fit even without scratch.
        let (budget, held, baseline) = headroom(retained + 256);
        let one = json::archive_manifest(&bytes, &budget, &|| false).unwrap();
        drop(one);
        assert_eq!(budget.retained_bytes(), baseline);
        let combined = format!(
            r#"{{"document":{{"asset":{{"texture_sets":[{{"layers":[{{"operation":{{"strokes":[{{"path":{path}}},{{"path":{path}}}]}}}}]}}]}}}}}}"#
        );
        assert!(
            json::archive_manifest(combined.as_bytes(), &budget, &|| false)
                .err()
                .unwrap()
                .contains("budget")
        );
        assert_eq!(budget.retained_bytes(), baseline);
        drop(held);
        assert_eq!(budget.retained_bytes(), 0);
    }
}

#[test]
fn selective_archive_malformed_and_deterministically_cancelled_decode_release_capacity() {
    let bytes = envelope(
        r#"{"space":"uv_stabilized","input":[0,1],"dabs":[0,1]}"#,
        false,
    );
    let (budget, held, baseline) = headroom(32 * 1024);
    let mut invalid = bytes.clone();
    invalid.extend_from_slice(b" trailing");
    assert!(json::archive_manifest(&invalid, &budget, &|| false).is_err());
    assert_eq!(budget.retained_bytes(), baseline);

    // The predicate observes an already-admitted charge rather than relying on
    // sleep, scheduling, or a guessed callback count to cancel in flight.
    let observed_charge = Cell::new(false);
    let cancel = || {
        let charged = budget.retained_bytes() > baseline;
        observed_charge.set(observed_charge.get() || charged);
        charged
    };
    assert!(
        json::archive_manifest(&bytes, &budget, &cancel)
            .err()
            .unwrap()
            .contains("cancel")
    );
    assert!(observed_charge.get());
    assert_eq!(budget.retained_bytes(), baseline);
    drop(held);
    assert_eq!(budget.retained_bytes(), 0);
}

fn legacy_document() -> Document {
    let mesh = asset::mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "archive capacity",
    )
    .unwrap();
    let mut document = Document::default();
    document
        .set_asset(asset::AssetProject::new(mesh, [32, 64]).unwrap())
        .unwrap();
    document
}

#[test]
fn practical_legacy_resource_archive_is_not_charged_to_preparation() {
    use sha2::{Digest, Sha256};
    let mut document = legacy_document();
    // Opaque bytes are valid archived resources; this test makes no image
    // decode/render claim. 1MiB+17 is practical and 4096 times the free budget.
    let resource_bytes: Vec<u8> = (0..1024 * 1024 + 17)
        .map(|i| ((i * 73 + i / 251) % 256) as u8)
        .collect();
    let hash = format!("{:x}", Sha256::digest(&resource_bytes));
    Arc::make_mut(document.asset.as_mut().unwrap())
        .resources
        .insert(
            hash.clone(),
            Arc::new(asset::Resource {
                name: "opaque archival capacity fixture".into(),
                sha256: hash.clone(),
                provenance: None,
                bytes: Arc::new(resource_bytes),
            }),
        );
    let bytes = asset::archive::encode(&document).unwrap();
    let (budget, held, baseline) = headroom(256);
    let (decoded, permit) =
        asset::archive::decode_with_capacity(&bytes, &|| false, &Counters::default(), &budget)
            .unwrap();
    assert_eq!(decoded, document);
    assert_eq!(
        decoded.asset.as_ref().unwrap().resources[&hash].bytes.len(),
        1024 * 1024 + 17
    );
    assert_eq!(budget.retained_bytes(), baseline);
    drop((decoded, permit));
    assert_eq!(budget.retained_bytes(), baseline);
    drop(held);
    assert_eq!(budget.retained_bytes(), 0);
}

#[test]
fn decoded_new_tag_keeps_only_actual_typed_capacity_until_retirement() {
    use std::sync::atomic::Ordering;
    let mut document = legacy_document();
    let stroke: asset::Stroke = serde_json::from_value(json!({
        "evaluator_version":2,"reference_resolution":[32,64],"mode":"paint",
        "brush":asset::Brush::default(),"clone_offset":[0,0],
        "path":{"space":"uv_stabilized",
            "settings":{"algorithm":"lazy_mouse_v1","distance":16,"finish":"stop"},
            "input":[{"position":[0.1,0.2],"pressure":1}],
            "dabs":[
                {"point":[0.5,0.6,1],"direction":[1,0],"source":{"type":"initial","index":0}},
                {"point":[0.7,0.8,0.5],"direction":[1,0],"source":{"type":"initial","index":0}}
            ]}
    }))
    .unwrap();
    let id = document.next_id;
    document.next_id += 1;
    Arc::make_mut(document.asset.as_mut().unwrap()).texture_sets[0]
        .layers
        .push(asset::MaterialLayer::new(
            id,
            "supplied capacity",
            asset::MaterialOperation::Paint {
                base: None,
                strokes: vec![stroke],
            },
        ));
    let encoded = asset::archive::encode(&document).unwrap();
    let budget = ScratchBudget::default();
    let (decoded, permit) =
        asset::archive::decode_with_capacity(&encoded, &|| false, &Counters::default(), &budget)
            .unwrap();
    assert_eq!(decoded, document);
    let layer = decoded.asset.as_ref().unwrap().texture_sets[0]
        .layers
        .last()
        .unwrap();
    let asset::MaterialOperation::Paint { strokes, .. } = &layer.operation else {
        panic!("paint fixture")
    };
    let asset::StrokePath::UvStabilized(path) = &strokes[0].path else {
        panic!("resolved fixture")
    };
    let expected =
        path.input.capacity() * size_of::<InputPoint>() + path.dabs.capacity() * size_of::<UvDab>();
    assert!(expected > 0);
    assert_eq!(budget.retained_bytes(), expected);
    drop((decoded, permit));
    assert_eq!(budget.retained_bytes(), 0);

    let counters = Counters::default();
    let cancel = || counters.validated_dabs.load(Ordering::Relaxed) > 0;
    assert!(
        asset::archive::decode_with_capacity(&encoded, &cancel, &counters, &budget)
            .err()
            .unwrap()
            .contains("cancel")
    );
    assert_eq!(counters.validated_dabs.load(Ordering::Relaxed), 1);
    assert_eq!(budget.retained_bytes(), 0);
    // The source document remains the independent authored reference after both
    // successful decode and cancellation; this helper owns no session or lease.
    assert_eq!(asset::archive::encode(&document).unwrap(), encoded);
}

// Patch only central-directory uncompressed sizes. The decoder must reject
// these advertised sizes before reading/allocating any represented payload.
// No large archive or multi-gigabyte vector is materialized by these fixtures.
fn advertised_archive(entries: &[(&str, u32)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, _) in entries {
        writer
            .start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(b"{}").unwrap();
    }
    let mut bytes = writer.finish().unwrap().into_inner();
    let positions: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter_map(|(index, value)| (value == b"PK\x01\x02").then_some(index))
        .collect();
    assert_eq!(positions.len(), entries.len());
    for (index, (_, size)) in positions.into_iter().zip(entries) {
        bytes[index + 24..index + 28].copy_from_slice(&size.to_le_bytes());
    }
    assert!(bytes.len() < 4096);
    bytes
}

#[test]
fn archive_advertised_manifest_blob_and_expanded_bounds_remain_separate() {
    let names: Vec<String> = (0..5).map(|i| format!("assets/{i:064x}")).collect();
    let blob = 512 * 1024 * 1024u32;
    let cases = [
        (
            vec![("manifest.json", 64 * 1024 * 1024 + 1)],
            "decoded limit",
        ),
        (vec![(names[0].as_str(), blob + 1)], "resource budget"),
        (vec![(names[0].as_str(), blob)], "Missing archive entry"),
        (
            names[..4]
                .iter()
                .map(|name| (name.as_str(), blob))
                .collect(),
            "Missing archive entry",
        ),
        (
            names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.as_str(), if i < 4 { blob } else { 1 }))
                .collect(),
            "resource budget",
        ),
    ];
    let (budget, held, baseline) = headroom(1);
    for (entries, expected) in cases {
        let bytes = advertised_archive(&entries);
        let error =
            asset::archive::decode_with_capacity(&bytes, &|| false, &Counters::default(), &budget)
                .err()
                .unwrap();
        assert!(error.contains(expected), "{error}: wanted {expected}");
        assert_eq!(budget.retained_bytes(), baseline);
    }
    drop(held);
    assert_eq!(budget.retained_bytes(), 0);
}
