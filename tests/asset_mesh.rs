use texture_workshop::asset::mesh;

const QUAD: &str = "o panel\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n";

#[test]
fn obj_surface_pick_returns_stable_triangle_and_uv() {
    let mesh = mesh::from_obj(QUAD.as_bytes(), "panel").unwrap();
    assert_eq!(mesh.triangles.len(), 2);
    let hit = mesh
        .raycast([0.75, 0.25, 1.0], [0.0, 0.0, -1.0])
        .unwrap()
        .unwrap();
    assert_eq!(hit.triangle, 0);
    assert!((hit.uv[0] - 0.75).abs() < 1e-5);
    assert!((hit.uv[1] - 0.25).abs() < 1e-5);
    assert_eq!(hit.mesh_hash, mesh.sha256);
    assert_eq!(mesh.uv_islands().unwrap(), vec![0, 0]);
    assert!(
        mesh.raycast([2.0, 2.0, 1.0], [0.0, 0.0, -1.0])
            .unwrap()
            .is_none()
    );
}

#[test]
fn mesh_import_rejects_missing_uv_and_nonfinite_geometry() {
    assert!(mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", "bad").is_err());
    assert!(mesh::from_obj(QUAD.replace("v 0 0 0", "v NaN 0 0").as_bytes(), "bad").is_err());
}

#[test]
fn mesh_hash_changes_when_geometry_changes() {
    let a = mesh::from_obj(QUAD.as_bytes(), "panel").unwrap();
    let b = mesh::from_obj(QUAD.replace("v 1 0 0", "v 2 0 0").as_bytes(), "panel").unwrap();
    assert_ne!(a.sha256, b.sha256);
    assert!(a.surface_point("stale", 0, [0.5, 0.25, 0.25]).is_err());
    assert!(a.surface_point(&a.sha256, 0, [-1.0, 1.0, 1.0]).is_err());
}

#[test]
fn obj_material_libraries_preserve_declared_assignments() {
    let geometry = QUAD
        .replace("f 1/1 2/2 3/3", "usemtl Ivory\nf 1/1 2/2 3/3")
        .replace("f 1/1 3/3 4/4", "usemtl Metal\nf 1/1 3/3 4/4");
    let with_libraries = format!("mtllib washer.mtl\n  mtllib\textra.mtl\n{geometry}");
    let actual = mesh::from_obj(with_libraries.as_bytes(), "panel").unwrap();
    let expected = mesh::from_obj(geometry.as_bytes(), "panel").unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.materials, ["Default", "Ivory", "Metal"]);
    assert_eq!(actual.triangles[0].material, 1);
    assert_eq!(actual.triangles[1].material, 2);
}

#[test]
fn raycast_edge_hit_has_valid_barycentric_coordinates() {
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n";
    let mesh = mesh::from_obj(obj.as_bytes(), "triangle").unwrap();
    let hit = mesh
        .raycast([0.001286, 0.998714, 1.0], [0.0, 0.0, -1.0])
        .unwrap()
        .unwrap();
    assert!(hit.barycentric.iter().all(|w| *w >= 0.0));
    assert!((hit.position[0] - 0.001286).abs() < 1e-6);
    assert!((hit.position[1] - 0.998714).abs() < 1e-6);
    assert!(
        mesh.surface_point(&mesh.sha256, 0, [-0.00000001, 0.5, 0.5])
            .is_err()
    );
}
