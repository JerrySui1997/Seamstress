//! Independent screen-selection fixtures; no GPU or application executable needed.
use texture_workshop::asset::{
    geometry::Camera,
    mesh,
    selection::{ScreenRegion, ScreenSelection, select_screen},
};

fn settings(region: ScreenRegion) -> ScreenSelection {
    ScreenSelection {
        hidden_parts: Vec::new(),
        hidden_faces: Vec::new(),
        camera: Camera {
            eye: [0., 0., 2.],
            target: [0., 0., 0.],
            up: [0., 1., 0.],
            vertical_fov_degrees: 90.,
            near: 0.1,
            far: 10.,
        },
        viewport: [16, 16],
        region,
        visible_only: true,
        respect_opacity: true,
        include_backfaces: true,
        materials: None,
    }
}

#[test]
fn explicit_backface_control_and_camera_depth_do_not_select_hidden_geometry() {
    let mut mesh = overlap();
    mesh.triangles.truncate(2);
    for triangle in &mut mesh.triangles {
        triangle.vertices.swap(0, 1);
    }
    let mut options = settings(ScreenRegion::Rectangle {
        bounds: [0., 0., 16., 16.],
    });
    options.include_backfaces = false;
    assert!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles
            .is_empty()
    );
    options.include_backfaces = true;
    assert_eq!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles,
        vec![0, 1]
    );
    for vertex in &mut mesh.vertices {
        vertex.position[2] = 3.;
    }
    assert!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles
            .is_empty()
    );
}
fn overlap() -> mesh::MeshAsset {
    mesh::from_obj(b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv -1 -1 -.5\nv 1 -1 -.5\nv 1 1 -.5\nv -1 1 -.5\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl front\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\nusemtl back\nf 5/1 6/2 7/3\nf 5/1 7/3 8/4\n","overlap").unwrap()
}
#[test]
fn screen_selection_ignores_hidden_parts_and_faces_as_occluders() {
    let mesh = overlap();
    let original = settings(ScreenRegion::Rectangle {
        bounds: [5., 5., 11., 11.],
    });
    for (field, value) in [
        ("hidden_parts", serde_json::json!([mesh.triangles[0].part])),
        ("hidden_faces", serde_json::json!([0, 1])),
    ] {
        let mut request = serde_json::to_value(&original).unwrap();
        request[field] = value;
        let request: ScreenSelection = serde_json::from_value(request).unwrap();
        assert_eq!(
            select_screen(&mesh, &request, &|_, _| Ok(1.), &|| false)
                .unwrap()
                .triangles,
            vec![2, 3]
        );
    }
}
#[test]
fn visible_screen_region_uses_depth_but_through_selects_both_surfaces() {
    let mesh = overlap();
    let mut options = settings(ScreenRegion::Rectangle {
        bounds: [5., 5., 11., 11.],
    });
    let visible = select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false).unwrap();
    assert_eq!(visible.triangles, vec![0, 1]);
    assert_eq!(visible.sampled_pixels, 36);
    options.visible_only = false;
    assert_eq!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles,
        vec![0, 1, 2, 3]
    );
}
#[test]
fn transparent_foreground_and_nonselected_occluders_have_distinct_meaning() {
    let mesh = overlap();
    let mut options = settings(ScreenRegion::Rectangle {
        bounds: [5., 5., 11., 11.],
    });
    let front = mesh.triangles[0].material;
    let back = mesh.triangles[2].material;
    assert_eq!(
        select_screen(
            &mesh,
            &options,
            &|material, _| Ok(if material == front { 0. } else { 1. }),
            &|| false
        )
        .unwrap()
        .triangles,
        vec![2, 3]
    );
    options.materials = Some(vec![back]);
    assert!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles
            .is_empty()
    );
    options.visible_only = false;
    assert_eq!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles,
        vec![2, 3]
    );
    options.respect_opacity = false;
    select_screen(
        &mesh,
        &options,
        &|_, _| panic!("Opacity must be bypassed"),
        &|| false,
    )
    .unwrap();
}
#[test]
fn lasso_winding_and_rectangle_agree_and_pixel_edges_are_half_open() {
    let mesh = overlap();
    let rect = settings(ScreenRegion::Rectangle {
        bounds: [5.5, 5.5, 10.5, 10.5],
    });
    let expected = select_screen(&mesh, &rect, &|_, _| Ok(1.), &|| false).unwrap();
    assert_eq!(expected.sampled_pixels, 25);
    for points in [
        vec![[5.5, 5.5], [10.5, 5.5], [10.5, 10.5], [5.5, 10.5]],
        vec![[5.5, 10.5], [10.5, 10.5], [10.5, 5.5], [5.5, 5.5]],
    ] {
        let lasso = settings(ScreenRegion::Lasso { points });
        let selected = select_screen(&mesh, &lasso, &|_, _| Ok(1.), &|| false).unwrap();
        assert_eq!(selected.triangles, expected.triangles);
        assert_eq!(selected.sampled_pixels, 25);
    }
}
#[test]
fn clipping_keeps_near_crossing_triangles_without_rejecting_the_whole_face() {
    let mesh = mesh::from_obj(
        b"v -.1 -.1 1.95\nv .8 -.6 0\nv -.8 -.6 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "near crossing",
    )
    .unwrap();
    let options = settings(ScreenRegion::Rectangle {
        bounds: [0., 0., 16., 16.],
    });
    assert_eq!(
        select_screen(&mesh, &options, &|_, _| Ok(1.), &|| false)
            .unwrap()
            .triangles,
        vec![0]
    );
}
#[test]
fn invalid_inputs_cancellation_and_sampler_errors_never_return_partial_selections() {
    let mesh = overlap();
    let options = settings(ScreenRegion::Rectangle {
        bounds: [5., 5., 11., 11.],
    });
    assert!(select_screen(&mesh, &options, &|_, _| Ok(1.), &|| true).is_err());
    assert!(
        select_screen(
            &mesh,
            &options,
            &|_, _| Err("fixture sampling failure".into()),
            &|| false
        )
        .unwrap_err()
        .contains("fixture sampling failure")
    );
    assert!(select_screen(&mesh, &options, &|_, _| Ok(f32::NAN), &|| false).is_err());
    for bounds in [
        [0., 0., 0., 1.],
        [-1., 0., 1., 1.],
        [0., 0., 17., 1.],
        [0., 0., f32::NAN, 1.],
    ] {
        assert!(
            select_screen(
                &mesh,
                &settings(ScreenRegion::Rectangle { bounds }),
                &|_, _| Ok(1.),
                &|| false
            )
            .is_err()
        );
    }
    let mut invalid = mesh.clone();
    invalid.triangles[0].vertices[0] = u32::MAX;
    assert!(select_screen(&invalid, &options, &|_, _| Ok(1.), &|| false).is_err());
}
#[test]
fn equal_depth_is_stable_and_opacity_receives_perspective_correct_uv() {
    let mut mesh = overlap();
    let options = settings(ScreenRegion::Rectangle {
        bounds: [5., 5., 11., 11.],
    });
    let first = mesh.triangles[0].clone();
    mesh.triangles.push(first);
    let result = select_screen(
        &mesh,
        &options,
        &|_, uv| {
            assert!(uv.iter().all(|v| (0.0..=1.).contains(v)));
            Ok(1.)
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(result.triangles, vec![0, 1]);
    let mesh = mesh::from_obj(
        b"v -.5 -.5 0\nv .5 -.5 1\nv 0 .5 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "sloped",
    )
    .unwrap();
    let options = settings(ScreenRegion::Rectangle {
        bounds: [8., 8., 9., 9.],
    });
    let (origin, direction) = options.camera.ray([8.5, 8.5], options.viewport).unwrap();
    let expected = mesh.raycast(origin, direction).unwrap().unwrap().uv;
    let seen = std::cell::Cell::new(false);
    select_screen(
        &mesh,
        &options,
        &|_, uv| {
            seen.set(true);
            assert!(
                (uv[0] - expected[0]).abs() < 1e-5 && (uv[1] - expected[1]).abs() < 1e-5,
                "{uv:?} vs {expected:?}"
            );
            Ok(1.)
        },
        &|| false,
    )
    .unwrap();
    assert!(seen.get());
}
