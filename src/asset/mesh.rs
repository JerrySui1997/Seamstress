use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

const MAX_VERTICES: usize = 8_000_000;
const MAX_TRIANGLES: usize = 4_000_000;
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Canonical UV coordinates have their origin at the lower left.
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Triangle {
    pub vertices: [u32; 3],
    pub material: u32,
    pub part: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshAsset {
    pub name: String,
    pub sha256: String,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<Triangle>,
    pub materials: Vec<String>,
    pub parts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_topology: Option<std::sync::Arc<super::polygon_loop::SourceTopology>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SurfacePoint {
    pub mesh_hash: String,
    pub triangle: u32,
    pub barycentric: [f32; 3],
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub material: u32,
    pub part: u32,
}

pub fn import(root: &Path, path: &Path) -> Result<MeshAsset, String> {
    let path = crate::bridge::resolve_path(root, &path.to_string_lossy(), true)?;
    let bytes = read_bounded(&path)?;
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    match path
        .extension()
        .and_then(|v| v.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("obj") => from_obj(&bytes, &name),
        Some("gltf" | "glb") => from_gltf(root, &path, &bytes, &name),
        _ => Err("Choose a UV-ready OBJ, GLB or glTF mesh".into()),
    }
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_FILE_BYTES {
        return Err("Mesh resource exceeds 512 MiB".into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

pub fn from_obj(bytes: &[u8], name: &str) -> Result<MeshAsset, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let mut material_names = vec!["Default".to_string()];
    let mut normalized = String::with_capacity(text.len() + 40);
    normalized.push_str("mtllib texture-workshop-materials.mtl\n");
    for line in text.lines() {
        let trimmed = line.trim();
        let directive = trimmed.split_whitespace().next().unwrap_or_default();
        if directive == "mtllib" {
            continue;
        }
        if directive == "usemtl" {
            let name = trimmed[directive.len()..].trim().to_string();
            if !material_names.contains(&name) {
                material_names.push(name);
            }
        }
        normalized.push_str(line);
        normalized.push('\n');
    }
    // Supply declared material names to the geometry parser even for an OBJ
    // whose external MTL is absent. Texturing uses these stable assignments.
    let models = parse_obj_models(&normalized, &material_names, true, true)?;
    let has_polygons = normalized.lines().any(|line| {
        let mut tokens = line.split('#').next().unwrap_or("").split_whitespace();
        tokens.next() == Some("f") && tokens.count() > 3
    });
    let polygons = if has_polygons {
        Some(parse_obj_models(
            &normalized,
            &material_names,
            false,
            false,
        )?)
    } else {
        None
    };
    let mut mesh = MeshAsset::empty(name, material_names);
    for model in models {
        let source = model.mesh;
        let count = source.positions.len() / 3;
        if source.texcoords.len() != count * 2 {
            return Err(format!("Mesh part '{}' needs UV coordinates", model.name));
        }
        if mesh.vertices.len().saturating_add(count) > MAX_VERTICES {
            return Err("Mesh vertex limit exceeded".into());
        }
        let offset = mesh.vertices.len() as u32;
        let part = mesh.parts.len() as u32;
        mesh.parts.push(model.name);
        for index in 0..count {
            mesh.vertices.push(Vertex {
                position: source.positions[index * 3..index * 3 + 3]
                    .try_into()
                    .map_err(|_| "Invalid position")?,
                normal: source
                    .normals
                    .get(index * 3..index * 3 + 3)
                    .and_then(|v| v.try_into().ok())
                    .unwrap_or([0.; 3]),
                uv: [source.texcoords[index * 2], source.texcoords[index * 2 + 1]],
                tangent: [0.; 4],
            });
        }
        for triangle in source.indices.as_chunks::<3>().0 {
            mesh.triangles.push(Triangle {
                vertices: [
                    triangle[0] + offset,
                    triangle[1] + offset,
                    triangle[2] + offset,
                ],
                material: source.material_id.unwrap_or(0) as u32,
                part,
            });
        }
    }
    if let Some(models) = polygons {
        mesh.source_topology = super::polygon_loop::from_obj_models(&models, &mesh)?;
    }
    mesh.finish()?;
    Ok(mesh)
}

fn parse_obj_models(
    text: &str,
    names: &[String],
    triangulate: bool,
    single_index: bool,
) -> Result<Vec<tobj::Model>, String> {
    let mut input = std::io::Cursor::new(text.as_bytes());
    tobj::load_obj_buf(
        &mut input,
        &tobj::LoadOptions {
            triangulate,
            single_index,
            ..Default::default()
        },
        |_| {
            let materials = names
                .iter()
                .map(|name| tobj::Material {
                    name: name.clone(),
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            let lookup = names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.clone(), i))
                .collect();
            Ok((materials, lookup))
        },
    )
    .map(|(models, _)| models)
    .map_err(|e| format!("OBJ import: {e}"))
}

fn from_gltf(root: &Path, path: &Path, bytes: &[u8], name: &str) -> Result<MeshAsset, String> {
    use base64::Engine;
    let source = gltf::Gltf::from_slice(bytes).map_err(|e| format!("glTF import: {e}"))?;
    let mut buffers = Vec::new();
    let mut total_bytes = 0usize;
    for buffer in source.buffers() {
        let data = match buffer.source() {
            gltf::buffer::Source::Bin => {
                source.blob.clone().ok_or("GLB binary buffer is missing")?
            }
            gltf::buffer::Source::Uri(uri) if uri.starts_with("data:") => {
                let (header, payload) = uri.split_once(',').ok_or("Invalid buffer URI")?;
                if !header.ends_with(";base64") {
                    return Err("Buffer data URI needs base64 encoding".into());
                }
                base64::engine::general_purpose::STANDARD
                    .decode(payload)
                    .map_err(|e| e.to_string())?
            }
            gltf::buffer::Source::Uri(uri) => {
                if uri.contains(':') || uri.contains('%') {
                    return Err("Use a plain workspace-relative glTF buffer path".into());
                }
                let resource = path.parent().ok_or("Missing mesh directory")?.join(uri);
                let resource =
                    crate::bridge::resolve_path(root, &resource.to_string_lossy(), true)?;
                read_bounded(&resource)?
            }
        };
        total_bytes = total_bytes
            .checked_add(data.len())
            .ok_or("Buffer size overflow")?;
        if total_bytes > MAX_FILE_BYTES as usize || data.len() < buffer.length() {
            return Err("Invalid or excessive glTF buffer size".into());
        }
        buffers.push(data);
    }
    let mut materials = source
        .materials()
        .map(|m| m.name().unwrap_or("Material").to_string())
        .collect::<Vec<_>>();
    let default_material = materials.len() as u32;
    materials.push("Default".into());
    let mut mesh = MeshAsset::empty(name, materials);
    let scene = source
        .default_scene()
        .or_else(|| source.scenes().next())
        .ok_or("glTF has no scene")?;
    for node in scene.nodes() {
        append_node(
            &mut mesh,
            node,
            Mat4::IDENTITY,
            &buffers,
            default_material,
            0,
        )?;
    }
    mesh.finish()?;
    Ok(mesh)
}

fn append_node(
    mesh: &mut MeshAsset,
    node: gltf::Node<'_>,
    parent: Mat4,
    buffers: &[Vec<u8>],
    default_material: u32,
    depth: usize,
) -> Result<(), String> {
    if depth > 128 {
        return Err("Mesh node nesting exceeds limit".into());
    }
    let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if !transform.is_finite() || transform.determinant().abs() < 1e-12 {
        return Err("Mesh transform is singular or non-finite".into());
    }
    let normal_transform = transform.inverse().transpose();
    if let Some(source) = node.mesh() {
        let part = mesh.parts.len() as u32;
        mesh.parts.push(
            node.name()
                .or_else(|| source.name())
                .unwrap_or("Part")
                .into(),
        );
        for primitive in source.primitives() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                return Err("Mesh primitives must be triangles".into());
            }
            let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let positions = reader
                .read_positions()
                .ok_or("Mesh is missing positions")?
                .collect::<Vec<_>>();
            let uvs = reader
                .read_tex_coords(0)
                .ok_or("Mesh needs UV channel 0")?
                .into_f32()
                .collect::<Vec<_>>();
            let normals = reader.read_normals().map(Iterator::collect::<Vec<_>>);
            let indices = reader
                .read_indices()
                .map(|v| v.into_u32().collect::<Vec<_>>())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());
            if positions.len() != uvs.len()
                || normals.as_ref().is_some_and(|n| n.len() != positions.len())
                || indices.len() % 3 != 0
                || mesh.vertices.len().saturating_add(positions.len()) > MAX_VERTICES
            {
                return Err("Invalid mesh attribute lengths or resource limit".into());
            }
            let offset = mesh.vertices.len() as u32;
            for (i, position) in positions.iter().enumerate() {
                mesh.vertices.push(Vertex {
                    position: transform.transform_point3(Vec3::from(*position)).to_array(),
                    normal: normals
                        .as_ref()
                        .map(|n| {
                            normal_transform
                                .transform_vector3(Vec3::from(n[i]))
                                .normalize_or_zero()
                                .to_array()
                        })
                        .unwrap_or([0.; 3]),
                    uv: [uvs[i][0], 1.0 - uvs[i][1]],
                    tangent: [0.; 4],
                });
            }
            for triangle in indices.as_chunks::<3>().0 {
                if triangle.iter().any(|&i| i as usize >= positions.len()) {
                    return Err("Triangle index out of range".into());
                }
                let mut vertices = [
                    offset + triangle[0],
                    offset + triangle[1],
                    offset + triangle[2],
                ];
                if transform.determinant() < 0.0 {
                    vertices.swap(1, 2);
                }
                mesh.triangles.push(Triangle {
                    vertices,
                    material: primitive
                        .material()
                        .index()
                        .map(|i| i as u32)
                        .unwrap_or(default_material),
                    part,
                });
            }
        }
    }
    for child in node.children() {
        append_node(mesh, child, transform, buffers, default_material, depth + 1)?;
    }
    Ok(())
}

impl MeshAsset {
    fn empty(name: &str, materials: Vec<String>) -> Self {
        Self {
            name: name.into(),
            sha256: String::new(),
            vertices: vec![],
            triangles: vec![],
            materials,
            parts: vec![],
            source_topology: None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_cancellable(&|| false)
    }
    pub(crate) fn validate_cancellable(&self, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        if self.vertices.is_empty()
            || self.vertices.len() > MAX_VERTICES
            || self.triangles.is_empty()
            || self.triangles.len() > MAX_TRIANGLES
        {
            return Err("Mesh is empty or exceeds the geometry limit".into());
        }
        for vertex in &self.vertices {
            if cancel() {
                return Err("Stroke preparation cancelled".into());
            }
            if vertex
                .position
                .iter()
                .chain(&vertex.normal)
                .chain(&vertex.uv)
                .chain(&vertex.tangent)
                .any(|v| !v.is_finite())
            {
                return Err("Mesh contains non-finite geometry".into());
            }
            if vertex
                .uv
                .iter()
                .any(|&v| !(-0.00001..=1.00001).contains(&v))
            {
                return Err("This asset workflow requires UVs in the 0–1 tile".into());
            }
        }
        for triangle in &self.triangles {
            if cancel() {
                return Err("Stroke preparation cancelled".into());
            }
            if triangle
                .vertices
                .iter()
                .any(|&i| i as usize >= self.vertices.len())
                || triangle.material as usize >= self.materials.len()
                || triangle.part as usize >= self.parts.len()
            {
                return Err("Invalid mesh triangle binding".into());
            }
            let [a, b, c] = triangle
                .vertices
                .map(|i| Vec3::from(self.vertices[i as usize].position));
            if (b - a).cross(c - a).length_squared() < 1e-20 {
                return Err("Mesh contains degenerate triangles".into());
            }
        }
        if let Some(topology) = &self.source_topology {
            topology.validate(self, cancel)?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        self.validate()?;
        let mut normals = vec![Vec3::ZERO; self.vertices.len()];
        let mut tangents = normals.clone();
        let mut bitangents = normals.clone();
        for triangle in &self.triangles {
            let vertices = triangle.vertices.map(|i| &self.vertices[i as usize]);
            let [a, b, c] = vertices.map(|v| Vec3::from(v.position));
            let [ua, ub, uc] = vertices.map(|v| Vec2::from(v.uv));
            let e1 = b - a;
            let e2 = c - a;
            let du = ub - ua;
            let dv = uc - ua;
            let determinant = du.x * dv.y - du.y * dv.x;
            for index in triangle.vertices {
                normals[index as usize] += e1.cross(e2);
                if determinant.abs() > 1e-12 {
                    tangents[index as usize] += (e1 * dv.y - e2 * du.y) / determinant;
                    bitangents[index as usize] += (e2 * du.x - e1 * dv.x) / determinant;
                }
            }
        }
        for (i, vertex) in self.vertices.iter_mut().enumerate() {
            let mut n = Vec3::from(vertex.normal).normalize_or_zero();
            if n.length_squared() < 0.5 {
                n = normals[i].normalize_or_zero();
            }
            let mut t = (tangents[i] - n * n.dot(tangents[i])).normalize_or_zero();
            if t.length_squared() < 0.5 {
                t = n.any_orthonormal_vector();
            }
            let sign = if n.cross(t).dot(bitangents[i]) < 0. {
                -1.
            } else {
                1.
            };
            vertex.normal = n.to_array();
            vertex.tangent = [t.x, t.y, t.z, sign];
        }
        self.sha256 = self.identity_hash()?;
        Ok(())
    }

    fn identity_hash(&self) -> Result<String, String> {
        let encoded = if let Some(topology) = &self.source_topology {
            serde_json::to_vec(&(
                &self.vertices,
                &self.triangles,
                &self.materials,
                &self.parts,
                topology,
            ))
        } else {
            serde_json::to_vec(&(
                &self.vertices,
                &self.triangles,
                &self.materials,
                &self.parts,
            ))
        }
        .map_err(|e| e.to_string())?;
        Ok(format!("{:x}", Sha256::digest(encoded)))
    }

    pub fn verify_identity(&self) -> Result<(), String> {
        if self.identity_hash()? != self.sha256 {
            return Err("Mesh topology checksum does not match its authored geometry".into());
        }
        Ok(())
    }

    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        for vertex in &self.vertices {
            let p = Vec3::from(vertex.position);
            low = low.min(p);
            high = high.max(p);
        }
        (low.to_array(), high.to_array())
    }

    pub fn surface_point(
        &self,
        hash: &str,
        triangle: u32,
        barycentric: [f32; 3],
    ) -> Result<SurfacePoint, String> {
        if hash != self.sha256 {
            return Err("Surface binding is stale; inspect the current mesh".into());
        }
        if barycentric
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || (barycentric.iter().sum::<f32>() - 1.).abs() > 0.0001
        {
            return Err("Barycentric coordinates must be nonnegative and sum to one".into());
        }
        let face = self
            .triangles
            .get(triangle as usize)
            .ok_or("Unknown triangle")?;
        let mut position = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        let mut uv = Vec2::ZERO;
        for (index, weight) in face.vertices.iter().zip(barycentric) {
            let vertex = &self.vertices[*index as usize];
            position += Vec3::from(vertex.position) * weight;
            normal += Vec3::from(vertex.normal) * weight;
            uv += Vec2::from(vertex.uv) * weight;
        }
        Ok(SurfacePoint {
            mesh_hash: hash.into(),
            triangle,
            barycentric,
            position: position.to_array(),
            normal: normal.normalize_or_zero().to_array(),
            uv: uv.to_array(),
            material: face.material,
            part: face.part,
        })
    }

    pub fn raycast(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
    ) -> Result<Option<SurfacePoint>, String> {
        let origin = Vec3::from(origin);
        let direction = Vec3::from(direction);
        if !origin.is_finite() || !direction.is_finite() || direction.length_squared() < 1e-12 {
            return Err("Ray needs finite origin and nonzero direction".into());
        }
        let direction = direction.normalize();
        let mut nearest = f32::INFINITY;
        let mut hit = None;
        for (index, face) in self.triangles.iter().enumerate() {
            let [a, b, c] = face
                .vertices
                .map(|i| Vec3::from(self.vertices[i as usize].position));
            let e1 = b - a;
            let e2 = c - a;
            let p = direction.cross(e2);
            let determinant = e1.dot(p);
            if determinant.abs() < 1e-8 {
                continue;
            }
            let inverse = determinant.recip();
            let offset = origin - a;
            let u = offset.dot(p) * inverse;
            let q = offset.cross(e1);
            let v = direction.dot(q) * inverse;
            let distance = e2.dot(q) * inverse;
            if u >= 0. && v >= 0. && u + v <= 1. && distance >= 0. && distance < nearest {
                nearest = distance;
                // Match the rounded sum used by the acceptance test above: sequential
                // subtraction can produce a negative weight on an accepted edge.
                hit = Some(self.surface_point(&self.sha256, index as u32, [1. - (u + v), u, v])?);
            }
        }
        Ok(hit)
    }

    pub fn uv_islands(&self) -> Result<Vec<u32>, String> {
        self.uv_islands_cancellable(&|| false)
    }
    pub(crate) fn uv_islands_cancellable(
        &self,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u32>, String> {
        if cancel() {
            return Err("UV connectivity cancelled".into());
        }
        self.validate_cancellable(cancel)?;
        let mut parent: Vec<usize> = (0..self.triangles.len()).collect();
        let mut edges = HashMap::new();
        fn root(parent: &[usize], mut i: usize) -> usize {
            while parent[i] != i {
                i = parent[i];
            }
            i
        }
        for (i, triangle) in self.triangles.iter().enumerate() {
            if i % 1024 == 0 && cancel() {
                return Err("UV connectivity cancelled".into());
            }
            for edge in [[0, 1], [1, 2], [2, 0]] {
                let a = triangle.vertices[edge[0]];
                let b = triangle.vertices[edge[1]];
                let key = (triangle.material, a.min(b), a.max(b));
                if let Some(&other) = edges.get(&key) {
                    let from = root(&parent, i);
                    let to = root(&parent, other);
                    parent[from] = to;
                } else {
                    edges.insert(key, i);
                }
            }
        }
        let mut ids = BTreeMap::new();
        (0..parent.len())
            .map(|i| {
                if i % 1024 == 0 && cancel() {
                    return Err("UV connectivity cancelled".into());
                }
                let r = root(&parent, i);
                let next = ids.len() as u32;
                Ok(*ids.entry(r).or_insert(next))
            })
            .collect()
    }
}
