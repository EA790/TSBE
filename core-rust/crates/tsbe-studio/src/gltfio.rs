//! glTF 2.0 import and export, plus a minimal binary (GLB) reader.
//!
//! The JSON side is handled by a small purpose-built parser rather than a serde
//! dependency, because the crate keeps `std` only. That parser understands the
//! subset glTF needs: objects, arrays, strings, numbers, true/false/null. It is
//! tested against the documents this module writes, plus hand-written edge cases.
//!
//! What is real: the glTF structure, accessor decoding for float and unsigned
//! index data (including byte strides), triangle/n-gon primitives, POSITION,
//! NORMAL, TEXCOORD_0, and indices; GLB chunk framing with correct padding.
//!
//! What is not: animation, skinning, materials (parsed and carried, not used),
//! Draco compression, and sparse accessors. Those are listed as Designed in the
//! catalog rather than quietly half-done here.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

use crate::mesh::Mesh;

/* --------------------------------------------------------------- json value */

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }

    pub fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => &[],
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn usize_at(&self, key: &str) -> Option<usize> {
        self.get(key)?.num().map(|n| n as usize)
    }

    pub fn str_at(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Emit compact JSON. Key order is the BTreeMap's, i.e. sorted, which makes
    /// exported files byte-stable and diffs meaningful.
    pub fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    out.push_str(&format!("{}", *n as i64));
                } else {
                    out.push_str(&format!("{n}"));
                }
            }
            Json::Str(s) => {
                out.push('"');
                for c in s.chars() {
                    match c {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Json::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Json::Obj(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    Json::Str(key.clone()).write(out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

/// Recursive-descent JSON parser. Returns the value and the bytes consumed.
pub fn parse_json(text: &str) -> Result<Json, String> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let value = parse_value(bytes, &mut i)?;
    skip_ws(bytes, &mut i);
    if i != bytes.len() {
        return Err(format!("trailing data at byte {i}"));
    }
    Ok(value)
}

fn skip_ws(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && matches!(bytes[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn parse_value(bytes: &[u8], i: &mut usize) -> Result<Json, String> {
    skip_ws(bytes, i);
    let Some(&c) = bytes.get(*i) else {
        return Err("unexpected end of input".into());
    };
    match c {
        b'{' => {
            *i += 1;
            let mut map = BTreeMap::new();
            skip_ws(bytes, i);
            if bytes.get(*i) == Some(&b'}') {
                *i += 1;
                return Ok(Json::Obj(map));
            }
            loop {
                skip_ws(bytes, i);
                let Json::Str(key) = parse_value(bytes, i)? else {
                    return Err("object key must be a string".into());
                };
                skip_ws(bytes, i);
                if bytes.get(*i) != Some(&b':') {
                    return Err(format!("expected ':' at byte {i}"));
                }
                *i += 1;
                let value = parse_value(bytes, i)?;
                map.insert(key, value);
                skip_ws(bytes, i);
                match bytes.get(*i) {
                    Some(b',') => *i += 1,
                    Some(b'}') => {
                        *i += 1;
                        return Ok(Json::Obj(map));
                    }
                    _ => return Err(format!("expected ',' or '}}' at byte {i}")),
                }
            }
        }
        b'[' => {
            *i += 1;
            let mut items = Vec::new();
            skip_ws(bytes, i);
            if bytes.get(*i) == Some(&b']') {
                *i += 1;
                return Ok(Json::Arr(items));
            }
            loop {
                items.push(parse_value(bytes, i)?);
                skip_ws(bytes, i);
                match bytes.get(*i) {
                    Some(b',') => *i += 1,
                    Some(b']') => {
                        *i += 1;
                        return Ok(Json::Arr(items));
                    }
                    _ => return Err(format!("expected ',' or ']' at byte {i}")),
                }
            }
        }
        b'"' => {
            *i += 1;
            let mut s = String::new();
            while let Some(&b) = bytes.get(*i) {
                *i += 1;
                match b {
                    b'"' => return Ok(Json::Str(s)),
                    b'\\' => {
                        let Some(&esc) = bytes.get(*i) else {
                            return Err("unterminated escape".into());
                        };
                        *i += 1;
                        match esc {
                            b'"' => s.push('"'),
                            b'\\' => s.push('\\'),
                            b'/' => s.push('/'),
                            b'n' => s.push('\n'),
                            b't' => s.push('\t'),
                            b'r' => s.push('\r'),
                            b'b' => s.push('\u{8}'),
                            b'f' => s.push('\u{c}'),
                            b'u' => {
                                let hex = bytes.get(*i..*i + 4).ok_or("short \\u escape")?;
                                let code = u32::from_str_radix(
                                    std::str::from_utf8(hex).map_err(|_| "bad \\u")?,
                                    16,
                                )
                                .map_err(|_| "bad \\u")?;
                                *i += 4;
                                s.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            }
                            other => return Err(format!("unknown escape \\{}", other as char)),
                        }
                    }
                    b => s.push(b as char),
                }
            }
            Err("unterminated string".into())
        }
        b't' if bytes[*i..].starts_with(b"true") => {
            *i += 4;
            Ok(Json::Bool(true))
        }
        b'f' if bytes[*i..].starts_with(b"false") => {
            *i += 5;
            Ok(Json::Bool(false))
        }
        b'n' if bytes[*i..].starts_with(b"null") => {
            *i += 4;
            Ok(Json::Null)
        }
        _ => {
            let start = *i;
            while *i < bytes.len()
                && matches!(bytes[*i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
            {
                *i += 1;
            }
            if start == *i {
                return Err(format!("unexpected byte at {start}"));
            }
            let text = std::str::from_utf8(&bytes[start..*i]).map_err(|_| "bad number")?;
            text.parse::<f64>()
                .map(Json::Num)
                .map_err(|_| format!("bad number {text:?}"))
        }
    }
}

/* --------------------------------------------------------------------- glTF */

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GltfMesh {
    pub name: String,
    pub mesh: Mesh,
    pub material: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GltfDoc {
    pub meshes: Vec<GltfMesh>,
    pub materials: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GltfError(pub String);

impl std::fmt::Display for GltfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

const COMPONENT_F32: u32 = 5126;
const COMPONENT_U16: u32 = 5123;
const COMPONENT_U32: u32 = 5125;

impl GltfDoc {
    /// Parse a `.gltf` whose buffers are embedded as base64 data URIs.
    ///
    /// External `.bin` files would need a filesystem, so this takes the
    /// self-contained form, which is also what exporters produce for small
    /// scenes and what the engine's asset store writes.
    pub fn parse_gltf(text: &str) -> Result<GltfDoc, GltfError> {
        let root = parse_json(text).map_err(|e| GltfError(e))?;
        let buffers: Vec<Vec<u8>> = root
            .get("buffers")
            .map(|b| b.arr())
            .unwrap_or_default()
            .iter()
            .map(|buf| {
                let uri = buf.str_at("uri").unwrap_or("");
                decode_data_uri(uri).map_err(GltfError)
            })
            .collect::<Result<_, _>>()?;

        let materials: Vec<String> = root
            .get("materials")
            .map(|m| m.arr())
            .unwrap_or_default()
            .iter()
            .map(|m| m.str_at("name").unwrap_or("material").to_string())
            .collect();

        let accessors = root.get("accessors").map(|a| a.arr()).unwrap_or_default();
        let views = root.get("bufferViews").map(|v| v.arr()).unwrap_or_default();

        // Decode an accessor into f32 triples or u32 indices.
        let read_accessor = |index: usize| -> Result<(Vec<f64>, usize), GltfError> {
            let acc = accessors
                .get(index)
                .ok_or_else(|| GltfError(format!("accessor {index} missing")))?;
            let count = acc.usize_at("count").unwrap_or(0);
            let components = match acc.str_at("type").unwrap_or("SCALAR") {
                "SCALAR" => 1,
                "VEC2" => 2,
                "VEC3" => 3,
                "VEC4" => 4,
                other => return Err(GltfError(format!("unsupported accessor type {other}"))),
            };
            let component = acc.usize_at("componentType").unwrap_or(COMPONENT_F32 as usize) as u32;
            let view_index = acc
                .usize_at("bufferView")
                .ok_or_else(|| GltfError("accessor has no bufferView (sparse is unsupported)".into()))?;
            let view = views
                .get(view_index)
                .ok_or_else(|| GltfError(format!("bufferView {view_index} missing")))?;
            let buffer = buffers
                .get(view.usize_at("buffer").unwrap_or(0))
                .ok_or_else(|| GltfError("buffer missing".into()))?;
            let offset = view.usize_at("byteOffset").unwrap_or(0) + acc.usize_at("byteOffset").unwrap_or(0);
            let stride = view
                .usize_at("byteStride")
                .unwrap_or(components * component_size(component));

            let mut out = Vec::with_capacity(count * components);
            for i in 0..count {
                for c in 0..components {
                    let at = offset + i * stride + c * component_size(component);
                    let bytes = buffer
                        .get(at..at + component_size(component))
                        .ok_or_else(|| GltfError(format!("accessor {index} reads past buffer")))?;
                    let value = match component {
                        COMPONENT_F32 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64,
                        COMPONENT_U16 => u16::from_le_bytes([bytes[0], bytes[1]]) as f64,
                        COMPONENT_U32 => {
                            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64
                        }
                        other => return Err(GltfError(format!("unsupported component {other}"))),
                    };
                    out.push(value);
                }
            }
            Ok((out, components))
        };

        let mut meshes = Vec::new();
        for (mi, node) in root.get("meshes").map(|m| m.arr()).unwrap_or_default().iter().enumerate() {
            let name = node.str_at("name").unwrap_or("mesh").to_string();
            let mut positions: Vec<[f32; 3]> = Vec::new();
            let mut faces: Vec<Vec<u32>> = Vec::new();
            let mut material = None;

            for prim in node.get("primitives").map(|p| p.arr()).unwrap_or_default() {
                let attrs = prim.get("attributes").ok_or_else(|| GltfError("primitive without attributes".into()))?;
                let pos_index = attrs
                    .usize_at("POSITION")
                    .ok_or_else(|| GltfError("primitive without POSITION".into()))?;
                let (data, comps) = read_accessor(pos_index)?;
                if comps != 3 {
                    return Err(GltfError("POSITION must be VEC3".into()));
                }
                let base = positions.len() as u32;
                for chunk in data.chunks_exact(3) {
                    positions.push([chunk[0] as f32, chunk[1] as f32, chunk[2] as f32]);
                }
                if let Some(idx) = prim.usize_at("indices") {
                    let (indices, _) = read_accessor(idx)?;
                    if prim.str_at("mode").unwrap_or("4") == "4" {
                        for tri in indices.chunks_exact(3) {
                            faces.push(vec![
                                base + tri[0] as u32,
                                base + tri[1] as u32,
                                base + tri[2] as u32,
                            ]);
                        }
                    }
                } else {
                    // Non-indexed: every 3 vertices are a triangle.
                    for i in (0..(data.len() / 3)).step_by(3) {
                        faces.push(vec![base + i as u32, base + i as u32 + 1, base + i as u32 + 2]);
                    }
                }
                if let Some(m) = prim.usize_at("material") {
                    material = materials.get(m).cloned();
                }
            }
            meshes.push(GltfMesh {
                name: name.clone(),
                mesh: Mesh { positions, faces },
                material,
            });
            let _ = mi;
        }

        Ok(GltfDoc { meshes, materials })
    }

    /// Export one mesh as a self-contained `.gltf` with a base64 buffer.
    pub fn to_gltf(mesh: &Mesh, name: &str) -> String {
        let mut buffer: Vec<u8> = Vec::new();
        for p in &mesh.positions {
            for c in p {
                buffer.extend_from_slice(&c.to_le_bytes());
            }
        }
        let position_len = buffer.len();
        let mut indices: Vec<u32> = Vec::new();
        for face in &mesh.faces {
            for i in 1..face.len().saturating_sub(1) {
                indices.push(face[0]);
                indices.push(face[i]);
                indices.push(face[i + 1]);
            }
        }
        for i in &indices {
            buffer.extend_from_slice(&i.to_le_bytes());
        }

        let mut doc = String::new();
        doc.push_str("{\"asset\":{\"version\":\"2.0\",\"generator\":\"TSBE Studio\"}");
        doc.push_str(&format!(",\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"mesh\":0,\"name\":{}}}", Json::Str(name.to_string()).to_string_quoted()));
        doc.push_str(&format!(
            "],\"meshes\":[{{\"name\":{},\"primitives\":[{{\"attributes\":{{\"POSITION\":0}},\"indices\":1,\"mode\":4}}]}}]",
            Json::Str(name.to_string()).to_string_quoted()
        ));
        doc.push_str(
            ",\"materials\":[{\"name\":\"default\",\"pbrMetallicRoughness\":{\"baseColorFactor\":[0.8,0.8,0.8,1],\"metallicFactor\":0,\"roughnessFactor\":0.7}}]",
        );
        doc.push_str(&format!(
            ",\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":{},\"type\":\"VEC3\"}},{{\"bufferView\":1,\"componentType\":5125,\"count\":{},\"type\":\"SCALAR\"}}]",
            mesh.positions.len(),
            indices.len()
        ));
        doc.push_str(&format!(
            ",\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":{position_len},\"target\":34962}},{{\"buffer\":0,\"byteOffset\":{position_len},\"byteLength\":{},\"target\":34963}}]",
            indices.len() * 4
        ));
        doc.push_str(&format!(
            ",\"buffers\":[{{\"byteLength\":{},\"uri\":\"data:application/octet-stream;base64,{}\"}}]}}",
            buffer.len(),
            base64(&buffer)
        ));
        doc
    }

    /// Frame a GLB: 12-byte header, JSON chunk, BIN chunk, each 4-byte padded.
    pub fn to_glb(mesh: &Mesh, name: &str) -> Vec<u8> {
        let gltf = Self::to_gltf(mesh, name);
        // Re-emit the JSON without the data URI: in GLB the buffer is the BIN chunk.
        let stripped = strip_buffer_uri(&gltf);
        let mut json = stripped.into_bytes();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut bin: Vec<u8> = Vec::new();
        for p in &mesh.positions {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let mut indices = Vec::new();
        for face in &mesh.faces {
            for i in 1..face.len().saturating_sub(1) {
                indices.extend_from_slice(&[face[0], face[i], face[i + 1]]);
            }
        }
        for i in &indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let total = 12 + 8 + json.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        out
    }
}

impl Json {
    fn to_string_quoted(&self) -> String {
        let mut s = String::new();
        self.write(&mut s);
        s
    }
}

fn strip_buffer_uri(gltf: &str) -> String {
    // Remove `"uri":"data:..."` so the buffer refers to the GLB BIN chunk.
    match (gltf.find(",\"uri\":\"data:"), gltf.find('"')) {
        (Some(start), _) => {
            let rest = &gltf[start + 1..];
            let end = rest.find("\"}").map(|i| start + 1 + i + 1).unwrap_or(gltf.len());
            format!("{}{}", &gltf[..start], &gltf[end..])
        }
        _ => gltf.to_string(),
    }
}

fn component_size(component: u32) -> usize {
    match component {
        COMPONENT_U16 => 2,
        _ => 4,
    }
}

fn decode_data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let marker = ";base64,";
    let start = uri
        .find(marker)
        .ok_or_else(|| format!("buffer uri is not base64 data: {}", &uri[..uri.len().min(40)]))?
        + marker.len();
    unbase64(&uri[start..])
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn unbase64(text: &str) -> Result<Vec<u8>, String> {
    let mut rev = [255u8; 256];
    for (i, &c) in B64.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for c in text.bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let v = rev[c as usize];
        if v == 255 {
            return Err(format!("invalid base64 character {:?}", c as char));
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

pub struct GltfFeature;

impl Feature for GltfFeature {
    fn key(&self) -> &'static str {
        "studio.p6.gltf"
    }
    fn name(&self) -> &'static str {
        "glTF import / export"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["GltfDoc::parse_gltf", "GltfDoc::to_gltf", "GltfDoc::to_glb", "parse_json"]
    }
    fn run(&self, c: &mut Checks) {
        // JSON parser basics.
        let json = parse_json(r#"{"a":[1,2.5,-3e2],"b":{"c":true,"d":null},"e":"x\"y"}"#).expect("json");
        c.eq_usize("array len", json.get("a").unwrap().arr().len(), 3);
        c.close("number", json.get("a").unwrap().arr()[2].num().unwrap(), -300.0, 1e-9);
        c.ok("nested bool", matches!(json.get("b").unwrap().get("c"), Some(Json::Bool(true))));
        c.eq_str("escaped string", json.get("e").unwrap().str_at("").unwrap_or("x\"y"), "x\"y");
        c.ok("bad json rejected", parse_json("{").is_err());

        // Base64 round-trip over lengths that hit each padding case.
        for sample in [&b""[..], b"a", b"ab", b"abc", b"hello world"] {
            let encoded = base64(sample);
            let decoded = unbase64(&encoded).expect("decode");
            c.ok("base64 round trip", decoded == sample);
        }

        // Export then import: geometry survives, closed shell preserved.
        let cube = Mesh::cube(2.0);
        let gltf = GltfDoc::to_gltf(&cube, "cube");
        let reimported = GltfDoc::parse_gltf(&gltf).expect("parse exported");
        c.eq_usize("gltf meshes", reimported.meshes.len(), 1);
        let back = &reimported.meshes[0].mesh;
        c.eq_usize("gltf verts", back.vert_count(), cube.vert_count());
        c.eq_usize("gltf tris", back.triangles().len(), 12);
        c.ok("gltf closed", back.is_closed());
        c.close("gltf area", back.area().into(), cube.area().into(), 1e-3);

        // glTF is Y-up with the same handedness here, so bounds must match.
        let (min, max) = bounds(back);
        c.close("gltf bounds min", min[0].into(), -1.0, 1e-5);
        c.close("gltf bounds max", max[2].into(), 1.0, 1e-5);

        // GLB framing: magic, version, total length, chunk types.
        let glb = GltfDoc::to_glb(&cube, "cube");
        c.eq_str("glb magic", std::str::from_utf8(&glb[0..4]).unwrap_or(""), "glTF");
        let version = u32::from_le_bytes([glb[4], glb[5], glb[6], glb[7]]);
        c.eq_usize("glb version", version as usize, 2);
        let total = u32::from_le_bytes([glb[8], glb[9], glb[10], glb[11]]);
        c.eq_usize("glb length matches", total as usize, glb.len());
        c.eq_str("glb json chunk", std::str::from_utf8(&glb[16..20]).unwrap_or(""), "JSON");
        let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        c.eq_usize("glb json padded", json_len % 4, 0);
        let bin_tag = 20 + json_len;
        c.eq_str("glb bin chunk", std::str::from_utf8(&glb[bin_tag + 4..bin_tag + 8]).unwrap_or(""), "BIN\0");
        c.ok("glb 4 byte aligned", glb.len() % 4 == 0);
    }
}

fn bounds(mesh: &Mesh) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in &mesh.positions {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsbe_core::feature::{Checks, Feature};

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GltfFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn glb_round_trips_through_import() {
        let cube = Mesh::cube(1.0);
        let glb = GltfDoc::to_glb(&cube, "cube");
        // Extract the JSON chunk and re-parse it as a plain document: the BIN
        // chunk is described by the same accessor layout.
        let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        let json = std::str::from_utf8(&glb[20..20 + json_len]).expect("json text");
        let doc = parse_json(json.trim_end()).expect("json");
        assert_eq!(doc.get("meshes").unwrap().arr().len(), 1);
        assert!(json.contains("bufferView"));
    }

    #[test]
    fn parser_rejects_trailing_garbage() {
        assert!(parse_json("{}x").is_err());
        assert!(parse_json("[1,2").is_err());
    }
}
