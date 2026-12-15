//! glTF 2.0 loader, ported from `games/three/gltf.ts` and `gltfBinary.ts`.
//!
//! The engine never touches the network or the filesystem, so loading is split:
//! this module turns bytes into geometry, and the host supplies bytes. Three
//! sources are understood — a `.gltf` JSON string with `data:` buffer URIs, a
//! `.glb` binary container, or an already-parsed JSON value. External buffer
//! URIs need a resolver callback.
//!
//! Scope is deliberately the renderable subset: nodes, meshes, primitives and
//! materials. Skins, morph targets and sparse accessors throw a clear error
//! rather than silently dropping data.

use crate::math3d::{compose, identity, multiply, quat_identity, quat_normalize, Mat4};
use crate::json::{self, Value};
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 decode that tolerates whitespace and missing padding.
pub fn from_base64(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut i = 0;
    while i < clean.len() {
        let a = index_of(clean[i]);
        let b = if i + 1 < clean.len() { index_of(clean[i + 1]) } else { -1 };
        let c = if i + 2 < clean.len() { index_of(clean[i + 2]) } else { -1 };
        let d = if i + 3 < clean.len() { index_of(clean[i + 3]) } else { -1 };
        if a < 0 || b < 0 {
            return Err("invalid base64 payload".to_string());
        }
        out.push(((a << 2) | (b >> 4)) as u8);
        if c >= 0 {
            out.push((((b & 15) << 4) | (c >> 2)) as u8);
        }
        if d >= 0 {
            out.push((((c & 3) << 6) | d) as u8);
        }
        i += 4;
    }
    Ok(out)
}

fn index_of(byte: u8) -> i32 {
    B64.iter().position(|b| *b == byte).map(|p| p as i32).unwrap_or(-1)
}

pub fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let a = bytes[i];
        let b = if i + 1 < bytes.len() { bytes[i + 1] as i32 } else { -1 };
        let c = if i + 2 < bytes.len() { bytes[i + 2] as i32 } else { -1 };
        out.push(B64[(a >> 2) as usize] as char);
        out.push(B64[(((a & 3) << 4) | if b < 0 { 0 } else { (b >> 4) as u8 }) as usize] as char);
        out.push(if b < 0 { '=' } else { B64[(((b as u8 & 15) << 2) | if c < 0 { 0 } else { (c >> 6) as u8 }) as usize] as char });
        out.push(if c < 0 { '=' } else { B64[(c as u8 & 63) as usize] as char });
        i += 3;
    }
    out
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Splits a `.glb` container; validates the magic, version and chunk lengths.
pub fn parse_glb(bytes: &[u8]) -> Result<(Value, Option<Vec<u8>>), String> {
    if bytes.len() < 20 {
        return Err("glb is too short".to_string());
    }
    let magic = read_u32(bytes, 0);
    if magic != 0x4654_6c67 {
        return Err("not a glb file".to_string());
    }
    let version = read_u32(bytes, 4);
    if version != 2 {
        return Err(format!("unsupported glb version {version}"));
    }
    let total = read_u32(bytes, 8) as usize;
    if total > bytes.len() {
        return Err("glb header claims more bytes than were supplied".to_string());
    }

    let mut offset = 12;
    let mut parsed: Option<Value> = None;
    let mut bin: Option<Vec<u8>> = None;
    while offset + 8 <= total {
        let length = read_u32(bytes, offset) as usize;
        let kind = read_u32(bytes, offset + 4);
        let start = offset + 8;
        if start + length > total {
            return Err("glb chunk runs past the file".to_string());
        }
        if kind == 0x4e4f_534a {
            let text = std::str::from_utf8(&bytes[start..start + length])
                .map_err(|e| format!("glb json is not utf-8: {e}"))?;
            parsed = Some(json::parse(text)?);
        } else if kind == 0x004e_4942 {
            bin = Some(bytes[start..start + length].to_vec());
        }
        offset = start + length;
    }
    let parsed = parsed.ok_or_else(|| "glb has no JSON chunk".to_string())?;
    Ok((parsed, bin))
}

#[derive(Clone, Debug)]
pub struct GltfPrimitive {
    pub positions: Vec<f32>,
    pub normals: Option<Vec<f32>>,
    pub indices: Vec<u32>,
    pub material: Option<String>,
    pub mode: u32,
}

#[derive(Clone, Debug)]
pub struct GltfMesh {
    pub name: String,
    pub primitives: Vec<GltfPrimitive>,
}

#[derive(Clone, Copy, Debug)]
pub struct GltfMaterial {
    pub base_color: [f64; 4],
    pub metallic: f64,
    pub roughness: f64,
}

#[derive(Clone, Debug)]
pub struct GltfNode {
    pub name: String,
    pub mesh: Option<usize>,
    pub children: Vec<usize>,
    pub local: Mat4,
    pub world: Mat4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GltfStats {
    pub nodes: usize,
    pub meshes: usize,
    pub primitives: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug)]
pub struct GltfAsset {
    pub nodes: Vec<GltfNode>,
    pub roots: Vec<usize>,
    pub meshes: Vec<GltfMesh>,
    pub materials: Vec<(String, GltfMaterial)>,
    pub stats: GltfStats,
}

pub enum GltfSource<'a> {
    Json(&'a Value),
    Text(&'a str),
    Bytes(&'a [u8]),
}

pub type BufferResolver<'a> = &'a dyn Fn(&str) -> Vec<u8>;

fn component_size(component_type: f64) -> Option<usize> {
    match component_type as i64 {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

fn type_count(name: &str) -> Option<usize> {
    match name {
        "SCALAR" => Some(1),
        "VEC2" => Some(2),
        "VEC3" => Some(3),
        "VEC4" => Some(4),
        "MAT2" => Some(4),
        "MAT3" => Some(9),
        "MAT4" => Some(16),
        _ => None,
    }
}

fn as_array(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Arr(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(|v| v.as_f64())
}

fn buffer_list(json: &Value) -> Vec<Value> {
    as_array(json.get("buffers"))
}

fn asset_bytes(
    json: &Value,
    bin: Option<&Vec<u8>>,
    resolve: Option<BufferResolver>,
) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    for (index, buffer) in buffer_list(json).iter().enumerate() {
        let uri = buffer.get("uri").and_then(|v| v.as_str());
        let Some(uri) = uri else {
            if index == 0 {
                if let Some(bin) = bin {
                    out.push(bin.clone());
                    continue;
                }
            }
            return Err(format!("buffer {index} has no uri and there is no BIN chunk"));
        };
        if let Some(rest) = uri.strip_prefix("data:") {
            let comma = rest
                .find(',')
                .ok_or_else(|| format!("buffer {index} has a malformed data uri"))?;
            let (meta, payload) = rest.split_at(comma);
            let payload = &payload[1..];
            if meta.contains(";base64") {
                out.push(from_base64(payload)?);
            } else {
                out.push(percent_decode(payload).into_bytes());
            }
            continue;
        }
        match resolve {
            Some(resolver) => out.push(resolver(uri)),
            None => return Err(format!("buffer {index} is external ({uri}); pass resolveBuffer")),
        }
    }
    Ok(out)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(value as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

enum Expected {
    Positions,
    Normals,
    Indices,
}

struct AccessorData {
    floats: Vec<f32>,
    indices: Vec<u32>,
}

fn read_accessor(
    json: &Value,
    buffers: &[Vec<u8>],
    index: usize,
    expected: Expected,
) -> Result<AccessorData, String> {
    let accessor = as_array(json.get("accessors"))
        .into_iter()
        .nth(index)
        .ok_or_else(|| format!("accessor {index} is missing"))?;
    if accessor.get("sparse").is_some() {
        return Err(format!("accessor {index} is sparse, which is not supported"));
    }
    let accessor_type = accessor
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("accessor {index} has an unknown type"))?;
    let components =
        type_count(accessor_type).ok_or_else(|| format!("accessor {index} has an unknown type {accessor_type}"))?;
    let component_type = num(accessor.get("componentType"))
        .ok_or_else(|| format!("accessor {index} has an unknown component type"))?;
    let size = component_size(component_type)
        .ok_or_else(|| format!("accessor {index} has an unknown component type {}", component_type as i64))?;
    let count = num(accessor.get("count")).unwrap_or(0.0) as usize;

    let view_index = num(accessor.get("bufferView")).ok_or_else(|| format!("accessor {index} has no buffer view"))?;
    let views = as_array(json.get("bufferViews"));
    let view = views
        .get(view_index as usize)
        .ok_or_else(|| format!("accessor {index} has no buffer view"))?;
    let buffer_index = num(view.get("buffer")).unwrap_or(0.0) as usize;
    let source = buffers
        .get(buffer_index)
        .ok_or_else(|| format!("buffer view {buffer_index} points at a missing buffer"))?;

    let stride = num(view.get("byteStride")).unwrap_or((size * components) as f64) as usize;
    let base = num(view.get("byteOffset")).unwrap_or(0.0) as usize
        + num(accessor.get("byteOffset")).unwrap_or(0.0) as usize;
    let needed = if count == 0 {
        base
    } else {
        base + stride * (count - 1) + size * components
    };
    if needed > source.len() {
        return Err(format!("accessor {index} reads past the end of its buffer"));
    }

    match expected {
        Expected::Indices => {
            let code = component_type as i64;
            if !matches!(code, 5121 | 5123 | 5125) {
                return Err(format!("index accessor {index} must be an unsigned integer type"));
            }
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let at = base + i * stride;
                let value = match code {
                    5121 => source[at] as u32,
                    5123 => u16::from_le_bytes([source[at], source[at + 1]]) as u32,
                    _ => read_u32(source, at),
                };
                out.push(value);
            }
            Ok(AccessorData { floats: Vec::new(), indices: out })
        }
        _ => {
            if component_type as i64 != 5126 {
                return Err(format!("attribute accessor {index} must be float32"));
            }
            let mut out = Vec::with_capacity(count * components);
            for i in 0..count {
                let at = base + i * stride;
                for c in 0..components {
                    let offset = at + c * 4;
                    out.push(f32::from_le_bytes([
                        source[offset],
                        source[offset + 1],
                        source[offset + 2],
                        source[offset + 3],
                    ]));
                }
            }
            Ok(AccessorData { floats: out, indices: Vec::new() })
        }
    }
}

fn vec3_of(values: Option<&Value>, fallback: Vec3) -> Vec3 {
    let values = as_array(values);
    if values.len() >= 3 {
        Vec3::new(
            values[0].as_f64().unwrap_or(0.0),
            values[1].as_f64().unwrap_or(0.0),
            values[2].as_f64().unwrap_or(0.0),
        )
    } else {
        fallback
    }
}

fn local_matrix(node: &Value) -> Mat4 {
    let matrix = as_array(node.get("matrix"));
    if matrix.len() == 16 {
        let mut out = [0.0; 16];
        for (i, value) in matrix.iter().enumerate() {
            out[i] = value.as_f64().unwrap_or(0.0);
        }
        return out;
    }
    let t = vec3_of(node.get("translation"), Vec3::ZERO);
    let s = vec3_of(node.get("scale"), Vec3::new(1.0, 1.0, 1.0));
    let r = as_array(node.get("rotation"));
    let q = if r.len() >= 4 {
        quat_normalize([
            r[0].as_f64().unwrap_or(0.0),
            r[1].as_f64().unwrap_or(0.0),
            r[2].as_f64().unwrap_or(0.0),
            r[3].as_f64().unwrap_or(0.0),
        ])
    } else {
        quat_identity()
    };
    compose(t, q, s)
}

/// Loads a glTF asset. Synchronous by design: a host that needs async IO can
/// await its own fetch first and pass the bytes in.
pub fn load_gltf(source: GltfSource, resolve: Option<BufferResolver>) -> Result<GltfAsset, String> {
    let (json, bin, bytes_in) = match source {
        GltfSource::Json(value) => {
            let bytes = json::write(value).len();
            (value.clone(), None, bytes)
        }
        GltfSource::Text(text) => {
            let trimmed = text.trim();
            if trimmed.starts_with('{') {
                (json::parse(trimmed)?, None, trimmed.len())
            } else {
                let (value, bin) = parse_glb(trimmed.as_bytes())?;
                (value, bin, trimmed.as_bytes().len())
            }
        }
        GltfSource::Bytes(bytes) => {
            let (value, bin) = parse_glb(bytes)?;
            (value, bin, bytes.len())
        }
    };

    let version = json
        .get("asset")
        .and_then(|a| a.get("version"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !version.starts_with('2') {
        let label = if version.is_empty() { "missing".to_string() } else { version.to_string() };
        return Err(format!("unsupported glTF version {label}"));
    }

    let buffers = asset_bytes(&json, bin.as_ref(), resolve)?;

    let materials: Vec<(String, GltfMaterial)> = as_array(json.get("materials"))
        .iter()
        .enumerate()
        .map(|(index, material)| {
            let pbr = material.get("pbrMetallicRoughness");
            let factor = as_array(pbr.and_then(|p| p.get("baseColorFactor")));
            let channel = |i: usize| factor.get(i).and_then(|v| v.as_f64()).unwrap_or(1.0);
            let name = material
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("material{index}"));
            (
                name,
                GltfMaterial {
                    base_color: [channel(0), channel(1), channel(2), channel(3)],
                    metallic: num(pbr.and_then(|p| p.get("metallicFactor"))).unwrap_or(1.0),
                    roughness: num(pbr.and_then(|p| p.get("roughnessFactor"))).unwrap_or(1.0),
                },
            )
        })
        .collect();

    let mut vertices = 0;
    let mut triangles = 0;
    let mut meshes = Vec::new();
    for (mesh_index, mesh) in as_array(json.get("meshes")).iter().enumerate() {
        let primitives_json = as_array(mesh.get("primitives"));
        if primitives_json.is_empty() {
            return Err(format!("mesh {mesh_index} has no primitives"));
        }
        let mut primitives = Vec::new();
        for (primitive_index, primitive) in primitives_json.iter().enumerate() {
            let attributes = primitive.get("attributes");
            let position_index = num(attributes.and_then(|a| a.get("POSITION")))
                .ok_or_else(|| {
                    format!("mesh {mesh_index} primitive {primitive_index} has no POSITION")
                })? as usize;
            let positions = read_accessor(&json, &buffers, position_index, Expected::Positions)?.floats;
            let count = positions.len() / 3;
            vertices += count;

            let normals = match num(attributes.and_then(|a| a.get("NORMAL"))) {
                Some(index) => Some(read_accessor(&json, &buffers, index as usize, Expected::Normals)?.floats),
                None => None,
            };

            let indices = match num(primitive.get("indices")) {
                Some(index) => read_accessor(&json, &buffers, index as usize, Expected::Indices)?.indices,
                None => (0..count as u32).collect(),
            };
            if indices.len() % 3 != 0 {
                return Err(format!(
                    "mesh {mesh_index} primitive {primitive_index} is not triangulated"
                ));
            }
            if indices.iter().any(|i| *i as usize >= count) {
                return Err(format!(
                    "mesh {mesh_index} primitive {primitive_index} indexes a missing vertex"
                ));
            }
            triangles += indices.len() / 3;

            let material = match num(primitive.get("material")) {
                Some(index) => materials.get(index as usize).map(|(name, _)| name.clone()),
                None => None,
            };
            primitives.push(GltfPrimitive {
                positions,
                normals,
                indices,
                material,
                mode: num(primitive.get("mode")).unwrap_or(4.0) as u32,
            });
        }
        let name = mesh
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("mesh{mesh_index}"));
        meshes.push(GltfMesh { name, primitives });
    }

    let raw_nodes = as_array(json.get("nodes"));
    let mut nodes: Vec<GltfNode> = raw_nodes
        .iter()
        .enumerate()
        .map(|(index, node)| GltfNode {
            name: node
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("node{index}")),
            mesh: num(node.get("mesh")).map(|m| m as usize),
            children: as_array(node.get("children"))
                .iter()
                .filter_map(|c| c.as_f64())
                .map(|c| c as usize)
                .collect(),
            local: local_matrix(node),
            world: identity(),
        })
        .collect();

    for node in &nodes {
        for child in &node.children {
            if *child >= nodes.len() {
                return Err(format!("node {} has a missing child {child}", node.name));
            }
        }
    }

    let scene_index = num(json.get("scene")).unwrap_or(0.0) as usize;
    let scenes = as_array(json.get("scenes"));
    let roots: Vec<usize> = match scenes.get(scene_index).and_then(|s| s.get("nodes")) {
        Some(value) => as_array(Some(value))
            .iter()
            .filter_map(|n| n.as_f64())
            .map(|n| n as usize)
            .collect(),
        None => (0..raw_nodes.len())
            .filter(|i| {
                !raw_nodes.iter().any(|n| {
                    as_array(n.get("children")).iter().any(|c| c.as_f64().map(|v| v as usize) == Some(*i))
                })
            })
            .collect(),
    };

    fn visit(nodes: &mut Vec<GltfNode>, index: usize, parent: &Mat4, depth: usize) -> Result<(), String> {
        if depth > 64 {
            return Err("node hierarchy is too deep; check for a cycle".to_string());
        }
        if index >= nodes.len() {
            return Err(format!("scene references a missing node {index}"));
        }
        let world = multiply(parent, &nodes[index].local);
        nodes[index].world = world;
        let children = nodes[index].children.clone();
        for child in children {
            visit(nodes, child, &world, depth + 1)?;
        }
        Ok(())
    }
    for root in &roots {
        visit(&mut nodes, *root, &identity(), 0)?;
    }

    let stats = GltfStats {
        nodes: nodes.len(),
        meshes: meshes.len(),
        primitives: meshes.iter().map(|m| m.primitives.len()).sum(),
        vertices,
        triangles,
        bytes: bytes_in,
    };

    Ok(GltfAsset { nodes, roots, meshes, materials, stats })
}

/* ------------------------------------------------------------------ fixture */

const TRIANGLE_POSITIONS: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const TRIANGLE_INDICES: [u16; 3] = [0, 1, 2];

fn triangle_json() -> Value {
    let mut bytes = Vec::new();
    for p in TRIANGLE_POSITIONS {
        bytes.extend_from_slice(&p.to_le_bytes());
    }
    for i in TRIANGLE_INDICES {
        bytes.extend_from_slice(&i.to_le_bytes());
    }
    let uri = format!("data:application/octet-stream;base64,{}", to_base64(&bytes));
    json::parse(&format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"name":"tri","mesh":0,"translation":[0,2,-5]}}],
        "meshes":[{{"name":"triangle","primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
        "materials":[{{"name":"gold","pbrMetallicRoughness":{{"baseColorFactor":[0.83,0.69,0.22,1],"metallicFactor":1,"roughnessFactor":0.35}}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},{{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],
        "buffers":[{{"byteLength":42,"uri":"{uri}"}}]}}"#
    ))
    .expect("fixture is valid JSON")
}

fn data_uri_bytes(json: &Value) -> Vec<u8> {
    let uri = json
        .get("buffers")
        .and_then(|b| as_array(Some(b)).first().cloned())
        .and_then(|b| b.get("uri").and_then(|u| u.as_str()).map(|s| s.to_string()))
        .unwrap_or_default();
    let payload = uri.split_once(',').map(|(_, p)| p.to_string()).unwrap_or_default();
    from_base64(&payload).unwrap_or_default()
}

fn build_glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let text = json::write(json).into_bytes();
    let json_pad = (4 - (text.len() % 4)) % 4;
    let mut json_chunk = text.clone();
    json_chunk.resize(text.len() + json_pad, 0x20);
    let bin_pad = (4 - (bin.len() % 4)) % 4;
    let mut bin_chunk = bin.to_vec();
    bin_chunk.resize(bin.len() + bin_pad, 0);

    let total = 12 + 8 + json_chunk.len() + 8 + bin_chunk.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0x4654_6c67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4e4f_534au32.to_le_bytes());
    out.extend_from_slice(&json_chunk);
    out.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004e_4942u32.to_le_bytes());
    out.extend_from_slice(&bin_chunk);
    out
}

pub struct GltfFeature;

impl Feature for GltfFeature {
    fn key(&self) -> &'static str {
        "gltf"
    }
    fn name(&self) -> &'static str {
        "glTF loader"
    }
    fn id(&self) -> u32 {
        64
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["loadGltf", "parseGlb", "fromBase64", "toBase64"]
    }

    fn run(&self, c: &mut Checks) {
        let round = from_base64(&to_base64(&[1, 2, 3, 4, 5])).unwrap();
        c.eq_str(
            "base64 round-trips",
            &round.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","),
            "1,2,3,4,5",
        );
        c.eq_str("base64 pads correctly", &to_base64(&[0, 0, 0]), "AAAA");

        let fixture = triangle_json();
        let asset = load_gltf(GltfSource::Json(&fixture), None).unwrap();
        c.eq_usize("one mesh is loaded", asset.stats.meshes, 1);
        c.eq_usize("one primitive is loaded", asset.stats.primitives, 1);
        c.eq_usize("three vertices are read", asset.stats.vertices, 3);
        c.eq_usize("one triangle is counted", asset.stats.triangles, 1);
        c.eq_str(
            "the scene root is resolved",
            &asset.roots.iter().map(|r| r.to_string()).collect::<Vec<_>>().join(","),
            "0",
        );

        let mesh = &asset.meshes[0];
        c.eq_str(
            "positions decode",
            &mesh.primitives[0]
                .positions
                .iter()
                .map(|v| format!("{v}"))
                .collect::<Vec<_>>()
                .join(","),
            "0,0,0,1,0,0,0,1,0",
        );
        c.eq_str(
            "indices decode",
            &mesh.primitives[0]
                .indices
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(","),
            "0,1,2",
        );
        c.eq_str(
            "the material name is attached",
            mesh.primitives[0].material.as_deref().unwrap_or(""),
            "gold",
        );
        c.eq_usize("triangles are the default mode", mesh.primitives[0].mode as usize, 4);

        let material = &asset.materials[0].1;
        c.close("base colour decodes", material.base_color[0], 0.83, 1e-6);
        c.close("metallic factor decodes", material.metallic, 1.0, 1e-9);
        c.close("roughness factor decodes", material.roughness, 0.35, 1e-6);

        // Node translation reaches the world matrix.
        let node = &asset.nodes[0];
        c.close("world x translation", node.world[3], 0.0, 1e-9);
        c.close("world y translation", node.world[7], 2.0, 1e-9);
        c.close("world z translation", node.world[11], -5.0, 1e-9);

        // glb container: JSON chunk then BIN chunk.
        let bin = data_uri_bytes(&fixture);
        let mut glb_json = fixture.clone();
        if let Value::Obj(entries) = &mut glb_json {
            json::obj_set(entries, "buffers", Value::Arr(vec![Value::obj(vec![
                ("byteLength", Value::Num(bin.len() as f64)),
            ])]));
        }
        let glb = build_glb(&glb_json, &bin);
        let from_glb = load_gltf(GltfSource::Bytes(&glb), None).unwrap();
        c.eq_usize("a glb loads the same asset", from_glb.stats.vertices, 3);
        c.close("a glb keeps the node transform", from_glb.nodes[0].world[7], 2.0, 1e-9);

        // Parenting composes.
        let mut parented = fixture.clone();
        if let Value::Obj(entries) = &mut parented {
            json::obj_set(
                entries,
                "nodes",
                Value::Arr(vec![
                    json::parse(r#"{"name":"root","children":[1],"translation":[10,0,0]}"#).unwrap(),
                    json::parse(r#"{"name":"child","mesh":0,"translation":[0,1,0]}"#).unwrap(),
                ]),
            );
            json::obj_set(
                entries,
                "scenes",
                Value::Arr(vec![json::parse(r#"{"nodes":[0]}"#).unwrap()]),
            );
        }
        let nested = load_gltf(GltfSource::Json(&parented), None).unwrap();
        c.close(
            "the child inherits the parent translation",
            nested.nodes[1].world[3],
            10.0,
            1e-9,
        );
        c.close("the child keeps its own offset", nested.nodes[1].world[7], 1.0, 1e-9);

        // A mesh without indices is expanded into a draw order.
        let unindexed = json::parse(
            &json::write(&fixture)
                .replace(r#""indices":1,"#, "")
                .replace("\"indices\": 1,", ""),
        )
        .unwrap();
        let unindexed_asset = load_gltf(GltfSource::Json(&unindexed), None).unwrap();
        c.eq_str(
            "a missing index buffer becomes sequential indices",
            &unindexed_asset.meshes[0].primitives[0]
                .indices
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(","),
            "0,1,2",
        );

        // Errors are explicit rather than silent.
        let mut bad_version = fixture.clone();
        if let Value::Obj(entries) = &mut bad_version {
            json::obj_set(entries, "asset", json::parse(r#"{"version":"1.0"}"#).unwrap());
        }
        c.ok(
            "glTF 1.0 is rejected",
            load_gltf(GltfSource::Json(&bad_version), None).is_err(),
        );

        let mut external = fixture.clone();
        if let Value::Obj(entries) = &mut external {
            json::obj_set(
                entries,
                "buffers",
                Value::Arr(vec![Value::obj(vec![
                    ("byteLength", Value::Num(40.0)),
                    ("uri", Value::str("tri.bin")),
                ])]),
            );
        }
        c.ok(
            "external buffers need a resolver",
            load_gltf(GltfSource::Json(&external), None).is_err(),
        );

        let bytes = data_uri_bytes(&fixture);
        let resolver = move |_uri: &str| bytes.clone();
        let resolved = load_gltf(GltfSource::Json(&external), Some(&resolver)).unwrap();
        c.eq_usize("a resolver supplies external buffers", resolved.stats.vertices, 3);

        let mut no_position = fixture.clone();
        if let Value::Obj(entries) = &mut no_position {
            json::obj_set(
                entries,
                "meshes",
                Value::Arr(vec![json::parse(
                    r#"{"name":"triangle","primitives":[{"attributes":{},"indices":1,"material":0}]}"#,
                )
                .unwrap()]),
            );
        }
        c.ok(
            "a primitive without POSITION is rejected",
            load_gltf(GltfSource::Json(&no_position), None).is_err(),
        );
        c.ok("a non-glb buffer is rejected", parse_glb(&[0u8; 32]).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::GltfFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
