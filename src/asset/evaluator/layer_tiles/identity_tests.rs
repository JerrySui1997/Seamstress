use super::*;
use std::cell::Cell;

fn project() -> AssetProject {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "identity",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [16, 8]).unwrap();
    let stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [16, 8],
        mode: PaintMode::Paint,
        clone_offset: [0.; 2],
        brush: Brush::default(),
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        },
    };
    let mut paint = MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke],
        },
    );
    paint.channels = [(Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers = vec![paint];
    project
}

fn keys(project: &AssetProject) -> Vec<Option<[u8; 32]>> {
    identities(
        project,
        &project.texture_sets[0],
        [16, 8],
        &[2],
        CACHE_CHANNELS,
        &|| false,
    )
    .unwrap()
}

fn resource(bytes: &[u8]) -> Arc<Resource> {
    Arc::new(Resource {
        name: "identity-only fixture".into(),
        sha256: "deliberately unchanged label".into(),
        provenance: None,
        bytes: Arc::new(bytes.to_vec()),
    })
}

#[test]
fn normal_and_height_only_paint_has_no_cache_identity() {
    let mut project = project();
    project.texture_sets[0].layers[0].channels = [
        (Channel::Normal, [0.5, 0.5, 1., 1.]),
        (Channel::Height, [0.; 4]),
    ]
    .into();
    assert_eq!(keys(&project), vec![None]);
}

#[test]
fn retained_unreferenced_image_does_not_invalidate_raw_paint() {
    let mut project = project();
    let before = keys(&project);
    project
        .resources
        .insert("unused".into(), resource(&[1, 2, 3]));
    assert_eq!(keys(&project), before);
    project
        .resources
        .insert("unused".into(), resource(&[9, 8, 7]));
    assert_eq!(keys(&project), before);
}

#[test]
fn actual_alpha_mesh_and_operation_inputs_change_identity() {
    let mut project = project();
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[0].operation
    {
        strokes[0].brush.alpha = Some("alpha".into());
    }
    project
        .resources
        .insert("alpha".into(), resource(&[1, 2, 3]));
    let original = keys(&project);
    assert_eq!(keys(&project), original);
    project
        .resources
        .insert("alpha".into(), resource(&[9, 8, 7]));
    assert_ne!(
        keys(&project),
        original,
        "same label cannot hide changed alpha bytes"
    );
    let changed_alpha = keys(&project);
    Arc::make_mut(&mut project.mesh).vertices[0].position[0] = 0.25;
    assert_ne!(
        keys(&project),
        changed_alpha,
        "same mesh label cannot hide changed geometry"
    );
    let changed_mesh = keys(&project);
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[0].operation
    {
        strokes[0].brush.flow = 0.5;
    }
    assert_ne!(keys(&project), changed_mesh);
}

#[test]
fn fill_and_noncacheable_channel_requests_skip_dependency_streams() {
    let mut project = project();
    project
        .resources
        .insert("unused".into(), resource(&[7; 1024]));
    for fill in [false, true] {
        if fill {
            project.texture_sets[0].layers[0].operation = MaterialOperation::Fill;
        }
        let calls = Cell::new(0);
        let result = identities(
            &project,
            &project.texture_sets[0],
            [16, 8],
            &[2],
            if fill {
                CACHE_CHANNELS
            } else {
                (1 << Channel::Height as u32) | (1 << Channel::Normal as u32)
            },
            &|| {
                calls.set(calls.get() + 1);
                calls.get() > 1
            },
        );
        assert_eq!(result.unwrap(), vec![None]);
        assert_eq!(
            calls.get(),
            1,
            "only the bounded node-selection scan should run"
        );
    }
}

fn cancel_at(project: &AssetProject, at: usize) {
    let calls = Cell::new(0);
    let result = identities(
        project,
        &project.texture_sets[0],
        [16, 8],
        &[2],
        CACHE_CHANNELS,
        &|| {
            calls.set(calls.get() + 1);
            calls.get() >= at
        },
    );
    assert_eq!(result.unwrap_err(), "Asset evaluation cancelled");
    assert_eq!(calls.get(), at);
}

#[test]
fn mesh_serialization_can_cancel_before_hashing_the_whole_mesh() {
    let mut project = project();
    let vertex = project.mesh.vertices[0].clone();
    Arc::make_mut(&mut project.mesh)
        .vertices
        .resize(8192, vertex);
    // Node selection + stream start succeed; the first 64KiB mesh boundary cancels.
    cancel_at(&project, 3);
}

#[test]
fn stroke_serialization_can_cancel_before_hashing_the_whole_operation() {
    let mut project = project();
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[0].operation
    {
        strokes[0].path = StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]; 10000],
        };
    }
    // Small mesh has completed; the first 64KiB operation boundary cancels.
    cancel_at(&project, 5);
}

#[test]
fn referenced_alpha_hashing_can_cancel_in_bounded_chunks() {
    let mut project = project();
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[0].operation
    {
        strokes[0].brush.alpha = Some("alpha".into());
    }
    project
        .resources
        .insert("alpha".into(), resource(&vec![7; 512 * 1024]));
    // Selection, small mesh/op streams and alpha collection finish first.
    // Cancellation then occurs after two 64KiB resource chunks, not after 512KiB.
    cancel_at(&project, 9);
}

#[test]
fn digest_writer_bounds_a_single_large_write_and_matches_json_bytes() {
    let bytes = vec![7; 512 * 1024];
    let mut digest = Sha256::new();
    let calls = Cell::new(0);
    let mut writer = DigestWriter {
        digest: &mut digest,
        remaining: 0,
        cancel: &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 3
        },
    };
    assert_eq!(
        writer.write_all(&bytes).unwrap_err().to_string(),
        "Asset evaluation cancelled"
    );
    assert_eq!(
        digest.finalize().as_slice(),
        Sha256::digest(&bytes[..128 * 1024]).as_slice()
    );
    assert_eq!(calls.get(), 3);

    let project = project();
    let mut streamed = Sha256::new();
    digest_json(&mut streamed, &project.mesh, &|| false).unwrap();
    let expected = Sha256::digest(serde_json::to_vec(&project.mesh).unwrap());
    assert_eq!(
        streamed.finalize(),
        expected,
        "streaming preserves canonical serialization bytes"
    );
}
