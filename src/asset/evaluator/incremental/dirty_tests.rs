use super::*;
use crate::asset::mesh::{MeshAsset, Triangle, Vertex};
use std::cell::Cell;

fn project() -> AssetProject {
    let mesh = MeshAsset {
        source_topology: None,
        name: "plane".into(),
        sha256: "mesh".into(),
        vertices: vec![
            Vertex {
                position: [0., 0., 0.],
                normal: [0., 0., 1.],
                uv: [0., 0.],
                tangent: [1., 0., 0., 1.],
            },
            Vertex {
                position: [1., 0., 0.],
                normal: [0., 0., 1.],
                uv: [1., 0.],
                tangent: [1., 0., 0., 1.],
            },
            Vertex {
                position: [0., 1., 0.],
                normal: [0., 0., 1.],
                uv: [0., 1.],
                tangent: [1., 0., 0., 1.],
            },
        ],
        triangles: vec![Triangle {
            vertices: [0, 1, 2],
            material: 0,
            part: 0,
        }],
        materials: vec!["material".into()],
        parts: vec!["part".into()],
    };
    let mut project = AssetProject::new(mesh, [1029, 513]).unwrap();
    let mut layer = MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    layer.channels = [(Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers.push(layer);
    project
}

fn stroke(point: [f32; 2], channel: Channel) -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 1,
        reference_resolution: [1029, 513],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 2.,
            channels: [(channel, [0.2, 0.2, 0.2, 1.])].into(),
            ..Brush::default()
        },
        path: StrokePath::Uv {
            points: vec![[point[0], point[1], 1.]],
        },
        clone_offset: [0.; 2],
    }
}

fn strokes(project: &mut AssetProject) -> &mut Vec<Stroke> {
    let MaterialOperation::Paint { strokes, .. } = &mut project.texture_sets[0].layers[0].operation
    else {
        panic!("paint fixture")
    };
    strokes
}

fn plan(
    old: &AssetProject,
    new: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<Dirty, String> {
    Dirty::between(old, new, &new.texture_sets[0], [1029, 513], cancel)
}

#[test]
fn source_tracking_changes_authored_identity_without_invalidating_material_tiles() {
    let original = project();
    let mut changed = original.clone();
    changed.resource_sources.insert(
        "a".repeat(64),
        vec![crate::asset::resources::ResourceSource::Workspace {
            path: "images/paint.png".into(),
        }],
    );
    assert!(!same_authored_project(&original, &changed, &|| false).unwrap());
    assert!(same_authored_project(&changed, &changed, &|| false).unwrap());
    assert!(same_authored_project(&changed, &changed, &|| true).is_err());
    let dirty = plan(&original, &changed, &|| false).unwrap();
    assert!(
        dirty
            .tiles
            .iter()
            .all(|channel| channel.iter().all(|value| !*value))
    );
}

fn assert_full(dirty: &Dirty) {
    for channel in Channel::ALL {
        assert!(dirty.channel_full(channel as usize), "{channel:?}");
    }
}

#[test]
fn cancellation_is_an_error_instead_of_a_full_fallback() {
    let old = project();
    assert_eq!(
        plan(&old, &old, &|| true).err().as_deref(),
        Some("Asset evaluation cancelled")
    );
}

#[test]
fn cancellation_is_polled_during_large_equal_content_comparisons() {
    for kind in ["mesh", "resource", "selection", "points"] {
        let mut old = project();
        match kind {
            "mesh" => {
                let mesh = Arc::make_mut(&mut old.mesh);
                mesh.vertices = vec![mesh.vertices[0].clone(); 32_768];
            }
            "resource" => {
                old.resources.insert(
                    "image".into(),
                    Arc::new(Resource {
                        name: "image".into(),
                        sha256: "image".into(),
                        provenance: None,
                        bytes: Arc::new(vec![12; 4 * 1024 * 1024]),
                    }),
                );
            }
            "selection" => old.selections.push(Selection {
                id: 3,
                name: "selection".into(),
                mesh_hash: "mesh".into(),
                triangles: vec![0; 32_768],
            }),
            _ => strokes(&mut old).push(Stroke {
                path: StrokePath::Uv {
                    points: vec![[0.1, 0.1, 1.]; 32_768],
                },
                ..stroke([0.1, 0.1], Channel::BaseColor)
            }),
        }
        let mut new = old.clone();
        if kind == "mesh" {
            new.mesh = Arc::new((*old.mesh).clone());
        }
        if kind == "resource" {
            let resource = Arc::make_mut(new.resources.get_mut("image").unwrap());
            resource.bytes = Arc::new(resource.bytes.as_ref().clone());
        }
        let calls = Cell::new(0);
        let result = plan(&old, &new, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 32
        });
        assert!(
            result.is_err(),
            "{kind} comparison did not observe cancellation"
        );
    }
}

#[test]
fn metadata_and_equal_independent_content_remain_clean() {
    let mut old = project();
    old.resources.insert(
        "image".into(),
        Arc::new(Resource {
            name: "old".into(),
            sha256: "old".into(),
            provenance: None,
            bytes: Arc::new(vec![1, 2, 3]),
        }),
    );
    old.selections.push(Selection {
        id: 3,
        name: "old".into(),
        mesh_hash: "mesh".into(),
        triangles: vec![0],
    });
    strokes(&mut old).push(stroke([0.1, 0.1], Channel::BaseColor));
    let mut new = old.clone();
    new.mesh = Arc::new((*old.mesh).clone());
    new.texture_sets[0].name = "renamed set".into();
    new.texture_sets[0].layers[0].name = "renamed layer".into();
    new.selections[0].name = "renamed selection".into();
    let resource = Arc::make_mut(new.resources.get_mut("image").unwrap());
    resource.name = "renamed resource".into();
    resource.sha256 = "metadata hash".into();
    resource.provenance = Some("new attribution".into());
    resource.bytes = Arc::new(vec![1, 2, 3]);
    assert!(plan(&old, &new, &|| false).unwrap().is_empty());
}

#[test]
fn shared_large_mesh_and_resource_arcs_do_not_scan_their_contents() {
    let mut old = project();
    let mesh = Arc::make_mut(&mut old.mesh);
    mesh.vertices = vec![mesh.vertices[0].clone(); 32_768];
    old.resources.insert(
        "image".into(),
        Arc::new(Resource {
            name: "image".into(),
            sha256: "image".into(),
            provenance: None,
            bytes: Arc::new(vec![12; 4 * 1024 * 1024]),
        }),
    );
    let new = old.clone();
    let calls = Cell::new(0);
    let dirty = plan(&old, &new, &|| {
        calls.set(calls.get() + 1);
        calls.get() > 32
    })
    .unwrap();
    assert!(dirty.is_empty());
}

#[test]
fn actual_resource_bytes_and_selection_order_override_metadata() {
    let mut old = project();
    old.resources.insert(
        "image".into(),
        Arc::new(Resource {
            name: "same".into(),
            sha256: "same".into(),
            provenance: None,
            bytes: Arc::new(vec![1; 65_537]),
        }),
    );
    old.selections.push(Selection {
        id: 3,
        name: "same".into(),
        mesh_hash: "mesh".into(),
        triangles: vec![0, 1],
    });
    let mut new = old.clone();
    let resource = Arc::make_mut(new.resources.get_mut("image").unwrap());
    Arc::make_mut(&mut resource.bytes)[65_536] = 2;
    assert_full(&plan(&old, &new, &|| false).unwrap());
    let mut new = old.clone();
    new.selections[0].triangles.reverse();
    assert_full(&plan(&old, &new, &|| false).unwrap());
}

#[test]
fn changed_mask_prefix_clone_remains_a_static_local_dependency() {
    let mut old = project();
    let mut clone = stroke([0.9, 0.5], Channel::BaseColor);
    clone.mode = PaintMode::Clone;
    old.texture_sets[0].layers[0].mask.strokes =
        vec![stroke([0.1, 0.5], Channel::BaseColor), clone];
    let mut new = old.clone();
    strokes(&mut new).push(stroke([0.1, 0.5], Channel::BaseColor));
    let dirty = plan(&old, &new, &|| false).unwrap();
    assert!(dirty.channel_dirty(Channel::BaseColor as usize));
    assert!(!dirty.channel_full(Channel::BaseColor as usize));
    assert!(!dirty.channel_dirty(Channel::Roughness as usize));
}

#[test]
fn visibility_only_invalidates_selected_channels_and_height_normals() {
    for channels in [vec![Channel::BaseColor], vec![Channel::Height]] {
        let mut old = project();
        old.texture_sets[0].layers[0].operation = MaterialOperation::Group;
        old.texture_sets[0].layers[0].channels =
            channels.iter().map(|channel| (*channel, [1.; 4])).collect();
        let mut new = old.clone();
        new.texture_sets[0].layers[0].enabled = false;
        let dirty = plan(&old, &new, &|| false).unwrap();
        for channel in Channel::ALL {
            let expected = channels.contains(&channel)
                || (channels.contains(&Channel::Height) && channel == Channel::Normal);
            assert_eq!(
                dirty.channel_dirty(channel as usize),
                expected,
                "{channel:?}"
            );
            assert_eq!(
                dirty.channel_full(channel as usize),
                expected,
                "{channel:?}"
            );
        }
    }
}

#[test]
fn moved_or_removed_paint_replaces_old_and_new_tiles() {
    let mut old = project();
    strokes(&mut old).push(stroke([0.1, 0.5], Channel::BaseColor));
    let mut new = old.clone();
    strokes(&mut new)[0] = stroke([0.9, 0.5], Channel::BaseColor);
    let dirty = plan(&old, &new, &|| false).unwrap();
    assert!(dirty.intersects(0, 0, 256, 256, 256));
    assert!(dirty.intersects(0, 768, 256, 256, 256));
    assert!(!dirty.intersects(0, 256, 256, 256, 256));
    assert!(!dirty.channel_dirty(Channel::Roughness as usize));
    assert!(!dirty.channel_full(Channel::BaseColor as usize));
    strokes(&mut new).clear();
    let removed = plan(&old, &new, &|| false).unwrap();
    assert!(removed.intersects(0, 0, 256, 256, 256));
    assert!(!removed.intersects(0, 768, 256, 256, 256));
}

#[test]
fn height_footprint_includes_normal_neighbor_halo() {
    // Keep the shader's Height requirement active before and after this edit;
    // switching the requirement is a separate whole-Normal invalidation case.
    let mut old = project();
    strokes(&mut old).push(stroke([0.9, 0.5], Channel::Height));
    let mut new = old.clone();
    let mut mark = stroke([254.5 / 1029., 0.5], Channel::Height);
    mark.brush.radius = 0.01;
    strokes(&mut new).push(mark);
    let dirty = plan(&old, &new, &|| false).unwrap();
    assert!(!dirty.intersects(Channel::Height as usize, 256, 256, 256, 256));
    assert!(dirty.intersects(Channel::Normal as usize, 256, 256, 256, 256));
}

// Retain the original compiled-program predicate as an independent oracle for
// the authored-state requirement. This compiles CPU data without creating a GPU.
fn compiled_height_requirement(project: &AssetProject) -> bool {
    let mut decoded = HashMap::new();
    let mut program = Program::new(project, &|| false, &mut decoded).unwrap();
    program
        .children(&project.texture_sets[0], None, &|| false)
        .unwrap();
    program.nodes.iter().any(|node| {
        node.kind[2] & (1 << 4) != 0
            && ((node.kind[0] == 0 && node.values[4][0] != 0.)
                || (node.kind[0] == 2 && node.images[1][0] != NONE))
    }) || program
        .strokes
        .iter()
        .any(|stroke| stroke.channels[0] & (1 << 4) != 0 && stroke.values[4][0] != 0.)
}

fn height_requirement_fixtures() -> Vec<(&'static str, AssetProject, bool)> {
    let mut fixtures = vec![("empty paint", project(), false)];
    for (name, operation, height, expected) in [
        (
            "nonzero fill",
            MaterialOperation::Fill,
            [0.2, 0., 0., 1.],
            true,
        ),
        (
            "zero fill",
            MaterialOperation::Fill,
            [0., 0.2, 0.2, 1.],
            false,
        ),
        (
            "transparent fill",
            MaterialOperation::Fill,
            [0.2, 0., 0., 0.],
            true,
        ),
        (
            "group value",
            MaterialOperation::Group,
            [0.2, 0., 0., 1.],
            false,
        ),
        (
            "adjustment value",
            MaterialOperation::Adjustment {
                exposure: 1.,
                saturation: 1.,
            },
            [0.2, 0., 0., 1.],
            false,
        ),
    ] {
        let mut fixture = project();
        let layer = &mut fixture.texture_sets[0].layers[0];
        layer.operation = operation;
        layer.channels = [(Channel::Height, height)].into();
        fixtures.push((name, fixture, expected));
    }
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        1,
        1,
        image::Rgba([128, 128, 128, 255]),
    ))
    .write_to(&mut image, image::ImageFormat::Png)
    .unwrap();
    let image = Arc::new(Resource {
        name: "height".into(),
        sha256: "height".into(),
        provenance: None,
        bytes: Arc::new(image.into_inner()),
    });
    for (name, layer_channel, image_channel, expected) in [
        (
            "selected projection",
            Channel::Height,
            Channel::Height,
            true,
        ),
        (
            "unselected projection",
            Channel::BaseColor,
            Channel::Height,
            false,
        ),
        (
            "projection without height image",
            Channel::Height,
            Channel::BaseColor,
            false,
        ),
    ] {
        let mut fixture = project();
        fixture.resources.insert("height".into(), image.clone());
        let layer = &mut fixture.texture_sets[0].layers[0];
        layer.channels = [(layer_channel, [1.; 4])].into();
        layer.operation = MaterialOperation::Projection {
            mapping: Default::default(),
            images: [(image_channel, "height".into())].into(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        };
        fixtures.push((name, fixture, expected));
    }
    for (name, mode, mask, height, opacity, expected) in [
        (
            "content height",
            PaintMode::Paint,
            false,
            [0.2; 4],
            1.,
            true,
        ),
        ("erase height", PaintMode::Erase, false, [0.2; 4], 1., true),
        ("clone height", PaintMode::Clone, false, [0.2; 4], 1., true),
        (
            "zero opacity height",
            PaintMode::Paint,
            false,
            [0.2; 4],
            0.,
            true,
        ),
        (
            "zero first component",
            PaintMode::Paint,
            false,
            [0., 0.2, 0.2, 1.],
            1.,
            false,
        ),
        ("mask height", PaintMode::Paint, true, [0.2; 4], 1., true),
        (
            "mask erase height",
            PaintMode::Erase,
            true,
            [0.2; 4],
            1.,
            true,
        ),
        (
            "mask clone height",
            PaintMode::Clone,
            true,
            [0.2; 4],
            1.,
            true,
        ),
    ] {
        let mut fixture = project();
        let mut mark = stroke([0.1, 0.5], Channel::Height);
        mark.mode = mode;
        mark.brush.channels = [(Channel::Height, height)].into();
        mark.brush.opacity = opacity;
        let layer = &mut fixture.texture_sets[0].layers[0];
        if mask {
            layer.operation = MaterialOperation::Fill;
            layer.mask.strokes.push(mark);
        } else {
            strokes(&mut fixture).push(mark);
        }
        fixtures.push((name, fixture, expected));
    }
    let mut cloned_color = project();
    let mut mark = stroke([0.1, 0.5], Channel::BaseColor);
    mark.mode = PaintMode::Clone;
    strokes(&mut cloned_color).push(mark);
    fixtures.push((
        "color clone uses general pipeline without height requirement",
        cloned_color,
        false,
    ));
    let mut normal_only = project();
    normal_only.texture_sets[0].layers[0].operation = MaterialOperation::Fill;
    normal_only.texture_sets[0].layers[0].channels =
        [(Channel::Normal, [0.001, 0., -1., 1.])].into();
    fixtures.push((
        "near-negative-Z normal does not require height",
        normal_only,
        false,
    ));
    let mut grouped = project();
    strokes(&mut grouped).push(stroke([0.1, 0.5], Channel::Height));
    let mut group = MaterialLayer::new(3, "color group", MaterialOperation::Group);
    group.channels = [(Channel::BaseColor, [1.; 4])].into();
    grouped.texture_sets[0].layers[0].parent = Some(3);
    grouped.texture_sets[0].layers.push(group);
    fixtures.push(("enabled color ancestor", grouped.clone(), true));
    let mut nested = grouped.clone();
    nested.texture_sets[0].layers[1].parent = Some(4);
    let mut outer = MaterialLayer::new(4, "outer group", MaterialOperation::Group);
    outer.channels = [(Channel::BaseColor, [1.; 4])].into();
    nested.texture_sets[0].layers.push(outer);
    fixtures.push(("enabled nested ancestors", nested.clone(), true));
    nested.texture_sets[0].layers[2].enabled = false;
    fixtures.push(("disabled grandparent", nested, false));
    grouped.texture_sets[0].layers[1].opacity = 0.;
    fixtures.push(("zero opacity ancestor", grouped.clone(), true));
    grouped.texture_sets[0].layers[1].enabled = false;
    fixtures.push(("disabled ancestor", grouped.clone(), false));
    grouped.texture_sets[0].layers[1].enabled = true;
    grouped.texture_sets[0].layers[0].enabled = false;
    fixtures.push(("disabled height child", grouped, false));
    let mut masked_group = project();
    masked_group.texture_sets[0].layers[0].operation = MaterialOperation::Group;
    masked_group.texture_sets[0].layers[0]
        .mask
        .strokes
        .push(stroke([0.1, 0.5], Channel::Height));
    fixtures.push(("group mask height", masked_group, true));
    fixtures
}

#[test]
fn height_requirement_matches_the_original_compiled_predicate() {
    for (name, project, expected) in height_requirement_fixtures() {
        assert_eq!(compiled_height_requirement(&project), expected, "{name}");
        assert_eq!(
            requires_height(&project.texture_sets[0], &|| false).unwrap(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn height_requirement_scans_are_cancellable() {
    let mut fixture = project();
    assert_eq!(
        requires_height(&fixture.texture_sets[0], &|| true)
            .err()
            .as_deref(),
        Some("Asset evaluation cancelled")
    );
    strokes(&mut fixture).extend((0..1024).map(|_| stroke([0.1, 0.5], Channel::BaseColor)));
    let calls = Cell::new(0);
    let result = requires_height(&fixture.texture_sets[0], &|| {
        calls.set(calls.get() + 1);
        calls.get() > 32
    });
    assert_eq!(result.err().as_deref(), Some("Asset evaluation cancelled"));
}

#[test]
fn first_and_last_height_stroke_invalidate_the_complete_normal_channel() {
    let mut empty = project();
    empty.texture_sets[0].layers[0]
        .channels
        .insert(Channel::Height, [0.; 4]);
    let mut painted = empty.clone();
    strokes(&mut painted).push(stroke([0.1, 0.5], Channel::Height));
    for (old, new) in [(&empty, &painted), (&painted, &empty)] {
        let dirty = plan(old, new, &|| false).unwrap();
        assert!(dirty.channel_full(Channel::Normal as usize));
        assert!(dirty.channel_dirty(Channel::Height as usize));
        assert!(!dirty.channel_full(Channel::Height as usize));
        assert!(!dirty.channel_dirty(Channel::Roughness as usize));
    }
}

#[test]
fn color_group_visibility_invalidates_normals_only_if_height_requirement_changes() {
    for other_height_source in [false, true] {
        let mut old = project();
        strokes(&mut old).push(stroke([0.1, 0.5], Channel::Height));
        old.texture_sets[0].layers[0].parent = Some(3);
        let mut group = MaterialLayer::new(3, "color group", MaterialOperation::Group);
        group.channels = [(Channel::BaseColor, [1.; 4])].into();
        old.texture_sets[0].layers.push(group);
        if other_height_source {
            let mut fill = MaterialLayer::new(4, "other height", MaterialOperation::Fill);
            fill.channels = [(Channel::Height, [0.1; 4])].into();
            old.texture_sets[0].layers.push(fill);
        }
        let mut new = old.clone();
        new.texture_sets[0].layers[1].enabled = false;
        let dirty = plan(&old, &new, &|| false).unwrap();
        assert!(dirty.channel_full(Channel::BaseColor as usize));
        assert!(!dirty.channel_dirty(Channel::Height as usize));
        assert_eq!(
            dirty.channel_full(Channel::Normal as usize),
            !other_height_source
        );
        assert_eq!(
            dirty.channel_dirty(Channel::Normal as usize),
            !other_height_source
        );
    }
}

#[test]
fn unchanged_height_requirement_keeps_later_height_edits_local() {
    let mut old = project();
    strokes(&mut old).push(stroke([0.9, 0.5], Channel::Height));
    let mut new = old.clone();
    strokes(&mut new).push(stroke([0.1, 0.5], Channel::Height));
    let dirty = plan(&old, &new, &|| false).unwrap();
    assert!(dirty.channel_dirty(Channel::Normal as usize));
    assert!(!dirty.channel_full(Channel::Normal as usize));
    assert!(!dirty.intersects(Channel::Normal as usize, 512, 256, 256, 256));
}

#[test]
fn structural_settings_and_global_inputs_preserve_full_fallbacks() {
    let old = project();
    type Edit = (&'static str, fn(&mut AssetProject));
    let edits: &[Edit] = &[
        ("opacity", |p| p.texture_sets[0].layers[0].opacity = 0.5),
        ("blend", |p| {
            p.texture_sets[0].layers[0].blend = BlendMode::Multiply
        }),
        ("channel value", |p| {
            p.texture_sets[0].layers[0]
                .channels
                .insert(Channel::BaseColor, [0.3; 4]);
        }),
        ("mask inversion", |p| {
            p.texture_sets[0].layers[0].mask.inverted = true
        }),
        ("mask stroke", |p| {
            p.texture_sets[0].layers[0]
                .mask
                .strokes
                .push(stroke([0.2, 0.2], Channel::BaseColor))
        }),
        ("mask image", |p| {
            p.texture_sets[0].layers[0].mask.image = Some("image".into())
        }),
        ("mask selection", |p| {
            p.texture_sets[0].layers[0].mask.selection = Some(3)
        }),
        ("operation", |p| {
            p.texture_sets[0].layers[0].operation = MaterialOperation::Fill
        }),
        ("id", |p| p.texture_sets[0].layers[0].id = 9),
        ("parent", |p| p.texture_sets[0].layers[0].parent = Some(9)),
        ("duplicate", |p| {
            let mut copy = p.texture_sets[0].layers[0].clone();
            copy.id = 9;
            p.texture_sets[0].layers.push(copy);
        }),
        ("remove", |p| p.texture_sets[0].layers.clear()),
        ("resolution", |p| p.texture_sets[0].resolution = [513, 1029]),
        ("material", |p| p.texture_sets[0].material = 1),
        ("geometry", |p| {
            Arc::make_mut(&mut p.mesh).vertices[0].position[0] = 0.1
        }),
        ("mesh metadata", |p| {
            Arc::make_mut(&mut p.mesh).name = "renamed".into()
        }),
        ("resource", |p| {
            p.resources.insert(
                "unused".into(),
                Arc::new(Resource {
                    name: "unused".into(),
                    sha256: "unused".into(),
                    provenance: None,
                    bytes: Arc::new(vec![1]),
                }),
            );
        }),
        ("selection", |p| {
            p.selections.push(Selection {
                id: 3,
                name: "unused".into(),
                mesh_hash: "mesh".into(),
                triangles: vec![0],
            })
        }),
    ];
    for (name, edit) in edits {
        let mut new = old.clone();
        edit(&mut new);
        let dirty = plan(&old, &new, &|| false).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_full(&dirty);
    }
    let mut old = old;
    let mut second = old.texture_sets[0].layers[0].clone();
    second.id = 3;
    old.texture_sets[0].layers.push(second);
    let mut new = old.clone();
    new.texture_sets[0].layers.swap(0, 1);
    assert_full(&plan(&old, &new, &|| false).unwrap());
}

#[test]
fn content_clones_force_full_only_after_a_content_stroke_change() {
    let mut old = project();
    let mut clone = stroke([0.9, 0.5], Channel::BaseColor);
    clone.mode = PaintMode::Clone;
    clone.clone_offset = [-0.8, 0.];
    strokes(&mut old).extend([stroke([0.1, 0.5], Channel::BaseColor), clone]);
    let mut hidden = old.clone();
    hidden.texture_sets[0].layers[0].enabled = false;
    let visibility = plan(&old, &hidden, &|| false).unwrap();
    assert!(!visibility.channel_dirty(Channel::Roughness as usize));
    assert!(plan(&old, &old, &|| false).unwrap().is_empty());
    let mut changed = old.clone();
    strokes(&mut changed).remove(1);
    assert_full(&plan(&old, &changed, &|| false).unwrap());
    let mut changed = old.clone();
    strokes(&mut changed)[0].brush.opacity = 0.5;
    assert_full(&plan(&old, &changed, &|| false).unwrap());
}

#[test]
fn frame_metadata_budget_falls_back_to_full_affected_channels_without_compiling() {
    let project = project();
    let stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [1029, 513],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 1. / 600000.,
            spacing: 1.,
            channels: [(Channel::Height, [0.001, 0.001, 0.001, 1.])].into(),
            ..Default::default()
        },
        path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
            mesh_hash: project.mesh.sha256.clone(),
            points: vec![
                SurfaceSample {
                    triangle: 0,
                    barycentric: [1., 0., 0.],
                    pressure: 1.,
                },
                SurfaceSample {
                    triangle: 0,
                    barycentric: [0., 1., 0.],
                    pressure: 1.,
                },
            ],
            reach: Default::default(),
            alignment: BrushAlignment::TangentPlane,
            sizing: BrushSizing::Object,
            view: None,
        }),
        clone_offset: [0.; 2],
    };
    let mut dirty = Dirty::new([1029, 513], false);
    dirty.stroke(&project, 0, &stroke, &|| false).unwrap();
    assert!(dirty.channel_full(Channel::Height as usize));
    assert!(dirty.channel_full(Channel::Normal as usize));
    assert!(!dirty.channel_dirty(Channel::BaseColor as usize));
}
