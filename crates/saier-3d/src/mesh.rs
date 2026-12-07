use std::fs;
use std::path::Path;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde_json::Value;
use thiserror::Error;

use crate::math::{Mat4, Vec3};

/// Single vertex inside a 3D reference mesh.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

/// Triangle mesh payload in world/model space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<[usize; 3]>,
}

/// Complete 3D scene composed of one or more triangle meshes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene3D {
    pub name: String,
    pub meshes: Vec<Mesh>,
    /// Detected VRM / glTF humanoid bone names when loading character rigs.
    pub humanoid_bones: Vec<String>,
}

/// Errors produced when loading `.obj`, `.glb`, `.gltf`, or `.vrm` reference models.
#[derive(Debug, Error)]
pub enum ModelError {
    #[error("I/O error reading 3D model: {0}")]
    Io(#[from] std::io::Error),

    #[error("unsupported 3D model extension '{0}' (supported: .obj, .glb, .gltf, .vrm)")]
    UnsupportedFormat(String),

    #[error("invalid 3D model data: {0}")]
    InvalidFormat(String),

    #[error("3D model contains no renderable triangles")]
    EmptyModel,
}

impl Scene3D {
    /// Normalizes all vertices so the model stands on `y = 0` with max extent ~`target_height`.
    pub fn normalize_to_ground(&mut self, target_height: f32) {
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        let mut count = 0usize;

        for mesh in &self.meshes {
            for v in &mesh.vertices {
                count += 1;
                for i in 0..3 {
                    min_p[i] = min_p[i].min(v.pos[i]);
                    max_p[i] = max_p[i].max(v.pos[i]);
                }
            }
        }
        if count == 0 {
            return;
        }
        let span_x = max_p[0] - min_p[0];
        let span_y = max_p[1] - min_p[1];
        let span_z = max_p[2] - min_p[2];
        let max_span = span_x.max(span_y).max(span_z).max(1e-4);
        let scale = target_height / max_span;
        let cx = (min_p[0] + max_p[0]) * 0.5;
        let min_y = min_p[1];
        let cz = (min_p[2] + max_p[2]) * 0.5;

        for mesh in &mut self.meshes {
            for v in &mut mesh.vertices {
                v.pos = [
                    (v.pos[0] - cx) * scale,
                    (v.pos[1] - min_y) * scale,
                    (v.pos[2] - cz) * scale,
                ];
            }
        }
    }

    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.indices.len()).sum()
    }
}

/// Loads an `.obj`, `.glb`, `.gltf`, or `.vrm` file from disk.
pub fn load_model_from_path(path: &Path) -> Result<Scene3D, ModelError> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Model")
        .to_owned();

    match ext.as_str() {
        "obj" => {
            let text = fs::read_to_string(path)?;
            load_obj_str(&text, &name)
        }
        "glb" | "vrm" => {
            let bytes = fs::read(path)?;
            load_glb_bytes(&bytes, &name)
        }
        "gltf" => load_gltf_path(path, &name),
        other => Err(ModelError::UnsupportedFormat(other.to_owned())),
    }
}

/// Parses a Wavefront `.obj` string into a normalized [`Scene3D`].
pub fn load_obj_str(source: &str, name: &str) -> Result<Scene3D, ModelError> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut indices: Vec<[usize; 3]> = Vec::new();

    for raw_line in source.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(tag) = parts.next() else {
            continue;
        };
        match tag {
            "v" => {
                let x = parse_f32(parts.next(), "v.x")?;
                let y = parse_f32(parts.next(), "v.y")?;
                let z = parse_f32(parts.next(), "v.z")?;
                positions.push([x, y, z]);
            }
            "vn" => {
                let x = parse_f32(parts.next(), "vn.x")?;
                let y = parse_f32(parts.next(), "vn.y")?;
                let z = parse_f32(parts.next(), "vn.z")?;
                normals.push(Vec3::new(x, y, z).normalized().to_array());
            }
            "f" => {
                let mut face_verts = Vec::new();
                for tok in parts {
                    let mut segs = tok.split('/');
                    let v_raw = segs
                        .next()
                        .ok_or_else(|| ModelError::InvalidFormat("empty face token".to_owned()))?;
                    let v_idx = resolve_obj_index(v_raw, positions.len())?;
                    let _vt = segs.next();
                    let vn_idx = match segs.next() {
                        Some(s) if !s.is_empty() => Some(resolve_obj_index(s, normals.len())?),
                        _ => None,
                    };
                    let n = vn_idx
                        .and_then(|i| normals.get(i).copied())
                        .unwrap_or([0.0, 0.0, 0.0]);
                    let out_idx = vertices.len();
                    vertices.push(Vertex {
                        pos: positions[v_idx],
                        normal: n,
                        color: [0.84, 0.85, 0.88],
                    });
                    face_verts.push(out_idx);
                }
                if face_verts.len() >= 3 {
                    for k in 1..(face_verts.len() - 1) {
                        let i0 = face_verts[0];
                        let i1 = face_verts[k];
                        let i2 = face_verts[k + 1];
                        let auto_n = compute_face_normal(
                            vertices[i0].pos,
                            vertices[i1].pos,
                            vertices[i2].pos,
                        );
                        for &idx in &[i0, i1, i2] {
                            if Vec3::from_array(vertices[idx].normal).length_sq() < 1e-6 {
                                vertices[idx].normal = auto_n;
                            }
                        }
                        indices.push([i0, i1, i2]);
                    }
                }
            }
            _ => {}
        }
    }

    if indices.is_empty() {
        return Err(ModelError::EmptyModel);
    }

    let mut scene = Scene3D {
        name: name.to_owned(),
        meshes: vec![Mesh {
            name: name.to_owned(),
            vertices,
            indices,
        }],
        humanoid_bones: Vec::new(),
    };
    scene.normalize_to_ground(1.9);
    Ok(scene)
}

/// Parses a binary `.glb` or `.vrm` buffer into a normalized [`Scene3D`].
pub fn load_glb_bytes(bytes: &[u8], name: &str) -> Result<Scene3D, ModelError> {
    if bytes.len() < 12 {
        return Err(ModelError::InvalidFormat("GLB header too short".to_owned()));
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if magic != 0x4654_6C67 || version != 2 {
        return Err(ModelError::InvalidFormat(format!(
            "invalid GLB magic/version: {magic:#x} v{version}"
        )));
    }

    let mut offset = 12usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let chunk_len = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let chunk_type = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        offset += 8;
        if offset + chunk_len > bytes.len() {
            return Err(ModelError::InvalidFormat(
                "truncated GLB chunk payload".to_owned(),
            ));
        }
        let payload = &bytes[offset..offset + chunk_len];
        offset += chunk_len;

        match chunk_type {
            0x4E4F_534A => json_chunk = Some(payload),
            0x004E_4942 => bin_chunk = Some(payload),
            _ => {}
        }
    }

    let json_bytes =
        json_chunk.ok_or_else(|| ModelError::InvalidFormat("missing JSON chunk".to_owned()))?;
    let root: Value = serde_json::from_slice(json_bytes)
        .map_err(|e| ModelError::InvalidFormat(format!("invalid glTF JSON: {e}")))?;

    let mut buffers = Vec::new();
    if let Some(bin) = bin_chunk {
        buffers.push(bin.to_vec());
    }
    parse_gltf_root(&root, &buffers, None, name)
}

fn load_gltf_path(path: &Path, name: &str) -> Result<Scene3D, ModelError> {
    let json_text = fs::read_to_string(path)?;
    let root: Value = serde_json::from_str(&json_text)
        .map_err(|e| ModelError::InvalidFormat(format!("invalid glTF JSON: {e}")))?;
    parse_gltf_root(&root, &[], path.parent(), name)
}

fn parse_gltf_root(
    root: &Value,
    preloaded_buffers: &[Vec<u8>],
    base_dir: Option<&Path>,
    name: &str,
) -> Result<Scene3D, ModelError> {
    let mut buffers: Vec<Vec<u8>> = preloaded_buffers.to_vec();
    if let Some(buf_defs) = root.get("buffers").and_then(Value::as_array) {
        for (idx, buf_def) in buf_defs.iter().enumerate() {
            if idx < buffers.len() {
                continue;
            }
            if let Some(uri) = buf_def.get("uri").and_then(Value::as_str) {
                if let Some(b64) = uri.split(";base64,").nth(1) {
                    let decoded = BASE64.decode(b64).map_err(|e| {
                        ModelError::InvalidFormat(format!("invalid data URI buffer: {e}"))
                    })?;
                    buffers.push(decoded);
                } else if let Some(dir) = base_dir {
                    let data = fs::read(dir.join(uri))?;
                    buffers.push(data);
                } else {
                    buffers.push(Vec::new());
                }
            } else {
                buffers.push(Vec::new());
            }
        }
    }

    let mut humanoid_bones = Vec::new();
    if let Some(vrm) = root.pointer("/extensions/VRM/humanoid/humanBones") {
        if let Some(arr) = vrm.as_array() {
            for entry in arr {
                if let Some(bone) = entry.get("bone").and_then(Value::as_str) {
                    humanoid_bones.push(bone.to_owned());
                }
            }
        }
    } else if let Some(vrmc) = root
        .pointer("/extensions/VRMC_vrm/humanoid/humanBones")
        .and_then(Value::as_object)
    {
        for key in vrmc.keys() {
            humanoid_bones.push(key.clone());
        }
    }

    let nodes = root
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let meshes_json = root
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut out_meshes = Vec::new();

    let scene_idx = root.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let root_nodes: Vec<usize> = root
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|s| s.get(scene_idx))
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_u64().map(|n| n as usize))
                .collect()
        })
        .unwrap_or_else(|| (0..nodes.len()).collect());

    let mut stack: Vec<(usize, Mat4)> = root_nodes
        .into_iter()
        .map(|idx| (idx, Mat4::IDENTITY))
        .collect();
    let mut visited = vec![false; nodes.len()];

    while let Some((node_idx, parent_xform)) = stack.pop() {
        let Some(node) = nodes.get(node_idx) else {
            continue;
        };
        if visited.get(node_idx).copied().unwrap_or(true) {
            continue;
        }
        visited[node_idx] = true;

        let local_xform = parse_node_matrix(node);
        let world_xform = parent_xform.mul_mat4(&local_xform);

        if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
            if let Some(mesh_val) = meshes_json.get(mesh_idx as usize) {
                if let Some(parsed) = parse_gltf_mesh(root, &buffers, mesh_val, &world_xform)? {
                    out_meshes.push(parsed);
                }
            }
        }

        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children {
                if let Some(cid) = child.as_u64() {
                    stack.push((cid as usize, world_xform));
                }
            }
        }
    }

    if out_meshes.is_empty() {
        // Fallback: load meshes directly if scene tree had no mesh nodes.
        for mesh_val in &meshes_json {
            if let Some(parsed) = parse_gltf_mesh(root, &buffers, mesh_val, &Mat4::IDENTITY)? {
                out_meshes.push(parsed);
            }
        }
    }

    if out_meshes.iter().all(|m| m.indices.is_empty()) {
        return Err(ModelError::EmptyModel);
    }

    let mut scene = Scene3D {
        name: name.to_owned(),
        meshes: out_meshes,
        humanoid_bones,
    };
    scene.normalize_to_ground(1.9);
    Ok(scene)
}

fn parse_node_matrix(node: &Value) -> Mat4 {
    if let Some(mat_arr) = node.get("matrix").and_then(Value::as_array) {
        if mat_arr.len() == 16 {
            let mut vals = [0.0_f32; 16];
            for (i, v) in mat_arr.iter().enumerate() {
                vals[i] = v.as_f64().unwrap_or(0.0) as f32;
            }
            return Mat4::from_col_major(&vals);
        }
    }
    let t = parse_f32_array3(node.get("translation"), [0.0, 0.0, 0.0]);
    let r = parse_f32_array4(node.get("rotation"), [0.0, 0.0, 0.0, 1.0]);
    let s = parse_f32_array3(node.get("scale"), [1.0, 1.0, 1.0]);
    Mat4::from_trs(t, r, s)
}

fn parse_gltf_mesh(
    root: &Value,
    buffers: &[Vec<u8>],
    mesh_val: &Value,
    world_xform: &Mat4,
) -> Result<Option<Mesh>, ModelError> {
    let mesh_name = mesh_val
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Mesh")
        .to_owned();
    let Some(primitives) = mesh_val.get("primitives").and_then(Value::as_array) else {
        return Ok(None);
    };

    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for prim in primitives {
        let mode = prim.get("mode").and_then(Value::as_u64).unwrap_or(4);
        if mode != 4 {
            continue; // TRIANGLES only
        }
        let Some(pos_acc) = prim
            .pointer("/attributes/POSITION")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
        else {
            continue;
        };
        let raw_positions = read_accessor_vec3(root, buffers, pos_acc)?;
        let raw_normals = prim
            .pointer("/attributes/NORMAL")
            .and_then(Value::as_u64)
            .map(|n| read_accessor_vec3(root, buffers, n as usize))
            .transpose()?;

        let base_vertex = vertices.len();
        for (idx, p) in raw_positions.iter().enumerate() {
            let wp = world_xform.transform_point(Vec3::from_array(*p));
            let wn = raw_normals
                .as_ref()
                .and_then(|ns| ns.get(idx))
                .map_or(Vec3::ZERO, |n| {
                    world_xform
                        .transform_vector(Vec3::from_array(*n))
                        .normalized()
                });
            vertices.push(Vertex {
                pos: wp.to_array(),
                normal: wn.to_array(),
                color: [0.85, 0.86, 0.89],
            });
        }

        let raw_idx: Vec<usize> = match prim.get("indices").and_then(Value::as_u64) {
            Some(idx_acc) => read_accessor_indices(root, buffers, idx_acc as usize)?,
            None => (0..raw_positions.len()).collect(),
        };

        for tri in raw_idx.as_chunks::<3>().0 {
            let i0 = base_vertex + tri[0];
            let i1 = base_vertex + tri[1];
            let i2 = base_vertex + tri[2];
            if i0 >= vertices.len() || i1 >= vertices.len() || i2 >= vertices.len() {
                continue;
            }
            let face_n = compute_face_normal(vertices[i0].pos, vertices[i1].pos, vertices[i2].pos);
            for &vi in &[i0, i1, i2] {
                if Vec3::from_array(vertices[vi].normal).length_sq() < 1e-6 {
                    vertices[vi].normal = face_n;
                }
            }
            indices.push([i0, i1, i2]);
        }
    }

    if indices.is_empty() {
        return Ok(None);
    }

    Ok(Some(Mesh {
        name: mesh_name,
        vertices,
        indices,
    }))
}

fn read_accessor_slice<'a>(
    root: &Value,
    buffers: &'a [Vec<u8>],
    accessor_idx: usize,
) -> Result<(&'a [u8], usize, usize, u64, usize), ModelError> {
    let accessor = root
        .get("accessors")
        .and_then(Value::as_array)
        .and_then(|a| a.get(accessor_idx))
        .ok_or_else(|| ModelError::InvalidFormat(format!("missing accessor {accessor_idx}")))?;
    let count = accessor
        .get("count")
        .and_then(Value::as_u64)
        .ok_or_else(|| ModelError::InvalidFormat("accessor missing count".to_owned()))?
        as usize;
    let comp_type = accessor
        .get("componentType")
        .and_then(Value::as_u64)
        .ok_or_else(|| ModelError::InvalidFormat("accessor missing componentType".to_owned()))?;
    let acc_offset = accessor
        .get("byteOffset")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;

    let bv_idx = accessor
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| ModelError::InvalidFormat("sparse accessors unsupported".to_owned()))?
        as usize;
    let bv = root
        .get("bufferViews")
        .and_then(Value::as_array)
        .and_then(|b| b.get(bv_idx))
        .ok_or_else(|| ModelError::InvalidFormat(format!("missing bufferView {bv_idx}")))?;
    let buf_idx = bv.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
    let bv_offset = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let bv_stride = bv.get("byteStride").and_then(Value::as_u64).unwrap_or(0) as usize;
    let buf = buffers
        .get(buf_idx)
        .ok_or_else(|| ModelError::InvalidFormat(format!("missing buffer {buf_idx}")))?;

    Ok((buf, bv_offset + acc_offset, bv_stride, comp_type, count))
}

fn read_accessor_vec3(
    root: &Value,
    buffers: &[Vec<u8>],
    accessor_idx: usize,
) -> Result<Vec<[f32; 3]>, ModelError> {
    let (buf, start, raw_stride, comp_type, count) =
        read_accessor_slice(root, buffers, accessor_idx)?;
    if comp_type != 5126 {
        return Err(ModelError::InvalidFormat(format!(
            "expected FLOAT (5126) for VEC3 accessor, got {comp_type}"
        )));
    }
    let stride = if raw_stride == 0 { 12 } else { raw_stride };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = start + i * stride;
        if base + 12 > buf.len() {
            return Err(ModelError::InvalidFormat(
                "accessor out of buffer bounds".to_owned(),
            ));
        }
        let x = f32::from_le_bytes([buf[base], buf[base + 1], buf[base + 2], buf[base + 3]]);
        let y = f32::from_le_bytes([buf[base + 4], buf[base + 5], buf[base + 6], buf[base + 7]]);
        let z = f32::from_le_bytes([buf[base + 8], buf[base + 9], buf[base + 10], buf[base + 11]]);
        out.push([x, y, z]);
    }
    Ok(out)
}

fn read_accessor_indices(
    root: &Value,
    buffers: &[Vec<u8>],
    accessor_idx: usize,
) -> Result<Vec<usize>, ModelError> {
    let (buf, start, raw_stride, comp_type, count) =
        read_accessor_slice(root, buffers, accessor_idx)?;
    let elem_size = match comp_type {
        5121 => 1, // UNSIGNED_BYTE
        5123 => 2, // UNSIGNED_SHORT
        5125 => 4, // UNSIGNED_INT
        other => {
            return Err(ModelError::InvalidFormat(format!(
                "unsupported index componentType {other}"
            )));
        }
    };
    let stride = if raw_stride == 0 {
        elem_size
    } else {
        raw_stride
    };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = start + i * stride;
        if base + elem_size > buf.len() {
            return Err(ModelError::InvalidFormat(
                "index accessor out of buffer bounds".to_owned(),
            ));
        }
        let val = match comp_type {
            5121 => usize::from(buf[base]),
            5123 => usize::from(u16::from_le_bytes([buf[base], buf[base + 1]])),
            5125 => u32::from_le_bytes([buf[base], buf[base + 1], buf[base + 2], buf[base + 3]])
                as usize,
            _ => unreachable!(),
        };
        out.push(val);
    }
    Ok(out)
}

fn parse_f32(tok: Option<&str>, label: &str) -> Result<f32, ModelError> {
    tok.ok_or_else(|| ModelError::InvalidFormat(format!("missing {label}")))?
        .parse::<f32>()
        .map_err(|e| ModelError::InvalidFormat(format!("invalid float {label}: {e}")))
}

fn resolve_obj_index(tok: &str, len: usize) -> Result<usize, ModelError> {
    let raw: isize = tok
        .parse()
        .map_err(|e| ModelError::InvalidFormat(format!("invalid OBJ index '{tok}': {e}")))?;
    let idx = if raw > 0 {
        (raw - 1) as usize
    } else if raw < 0 {
        len.checked_sub(raw.unsigned_abs()).ok_or_else(|| {
            ModelError::InvalidFormat("negative OBJ index out of range".to_owned())
        })?
    } else {
        return Err(ModelError::InvalidFormat("zero OBJ index".to_owned()));
    };
    if idx >= len {
        return Err(ModelError::InvalidFormat(format!(
            "OBJ index {idx} out of bounds ({len})"
        )));
    }
    Ok(idx)
}

fn parse_f32_array3(val: Option<&Value>, default: [f32; 3]) -> [f32; 3] {
    let Some(arr) = val.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(f64::from(default[0])) as f32,
        arr[1].as_f64().unwrap_or(f64::from(default[1])) as f32,
        arr[2].as_f64().unwrap_or(f64::from(default[2])) as f32,
    ]
}

fn parse_f32_array4(val: Option<&Value>, default: [f32; 4]) -> [f32; 4] {
    let Some(arr) = val.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 4 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(f64::from(default[0])) as f32,
        arr[1].as_f64().unwrap_or(f64::from(default[1])) as f32,
        arr[2].as_f64().unwrap_or(f64::from(default[2])) as f32,
        arr[3].as_f64().unwrap_or(f64::from(default[3])) as f32,
    ]
}

#[must_use]
pub(crate) fn compute_face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let va = Vec3::from_array(a);
    let vb = Vec3::from_array(b);
    let vc = Vec3::from_array(c);
    vb.sub(va).cross(vc.sub(va)).normalized().to_array()
}
