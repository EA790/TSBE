//! fbx — ASCII FBX geometry import and export.
//!
//! FBX is two formats wearing one extension. The binary form is a proprietary
//! node tree that no small parser handles correctly, so this module recognises
//! its magic and returns a clear error telling the caller to re-save as ASCII
//! (every DCC offers that option). The ASCII form is a nested node list, and the
//! geometry nodes are what a mesh importer actually needs:
//!
//! ```text
//! Geometry: 123, "Geometry::", "Mesh" {
//!     Vertices: *12 {
//!         a: 0,0,0,1,0,0,...
//!     }
//!     PolygonVertexIndex: *6 {
//!         a: 0,1,2,-4
//!     }
//! }
//! ```
//!
//! The one genuinely awkward rule is polygon termination: FBX stores the last
//! index of each polygon as `-(index + 1)`, so `-4` closes a polygon at vertex 3.
//! Export writes the same convention, and the round-trip test proves it.
//!
//! Simplified: geometry only. No transforms, materials, skinning, animation,
//! layers or 7.x binary nodes. Those rows are Designed in the catalog.

use std::fmt::Write as _;

use tsbe_core::feature::{Checks, Feature};

use crate::mesh::Mesh;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FbxError {
    Binary,
    Syntax(String),
    OutOfRange(String),
}

impl std::fmt::Display for FbxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FbxError::Binary => write!(
                f,
                "binary FBX is not supported; re-save as ASCII FBX"
            ),
            FbxError::Syntax(m) => write!(f, "FBX syntax: {m}"),
            FbxError::OutOfRange(m) => write!(f, "FBX index: {m}"),
        }
    }
}

const BINARY_MAGIC: &[u8] = b"Kaydara FBX Binary  \x00";

#[derive(Clone, Debug, PartialEq)]
pub struct FbxDoc {
    pub positions: Vec<[f32; 3]>,
    /// Polygons as vertex indices, variable length, matching the format's own
    /// representation.
    pub polygons: Vec<Vec<u32>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token<'a> {
    Ident(&'a str),
    Num(f64),
    Str(String),
    Sym(char),
    Star(usize),
}

fn tokenize(text: &str) -> Result<Vec<Token<'_>>, FbxError> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b';' => {
                // `;` comments run to end of line in ASCII FBX.
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' | b'}' | b',' | b':' => {
                out.push(Token::Sym(b as char));
                i += 1;
            }
            b'"' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return Err(FbxError::Syntax("unterminated string".into()));
                }
                out.push(Token::Str(text[start..i].to_string()));
                i += 1;
            }
            b'*' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let count = text[start..i]
                    .parse::<usize>()
                    .map_err(|_| FbxError::Syntax("array length after * is not a number".into()))?;
                out.push(Token::Star(count));
            }
            _ if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
                {
                    i += 1;
                }
                out.push(Token::Ident(&text[start..i]));
            }
            _ if b.is_ascii_digit() || b == b'-' || b == b'+' || b == b'.' => {
                let start = i;
                i += 1;
                while i < bytes.len()
                    && (bytes[i].is_ascii_digit()
                        || bytes[i] == b'.'
                        || bytes[i] == b'e'
                        || bytes[i] == b'E'
                        || bytes[i] == b'-'
                        || bytes[i] == b'+')
                {
                    // A sign is only part of the number at the start or after e.
                    if (bytes[i] == b'-' || bytes[i] == b'+')
                        && !matches!(bytes[i - 1], b'e' | b'E')
                    {
                        break;
                    }
                    i += 1;
                }
                let raw = &text[start..i];
                let value = raw
                    .parse::<f64>()
                    .map_err(|_| FbxError::Syntax(format!("bad number {raw:?}")))?;
                out.push(Token::Num(value));
            }
            other => {
                return Err(FbxError::Syntax(format!(
                    "unexpected character {:?} at byte {i}",
                    other as char
                )))
            }
        }
    }
    Ok(out)
}

/// Read `key: *n { a: ... }` or `key: ... { a: ... }` starting at token `at`.
/// Returns the numbers and the index just past the closing brace.
fn read_array(tokens: &[Token<'_>], at: usize) -> Result<(Vec<f64>, usize), FbxError> {
    let mut i = at;
    // Skip the `:` after the key and any separators, then an optional `*n`.
    while matches!(tokens.get(i), Some(Token::Sym(':')) | Some(Token::Sym(','))) {
        i += 1;
    }
    if matches!(tokens.get(i), Some(Token::Star(_))) {
        i += 1;
    }
    while matches!(tokens.get(i), Some(Token::Sym(','))) {
        i += 1;
    }
    match tokens.get(i) {
        Some(Token::Sym('{')) => i += 1,
        _ => return Err(FbxError::Syntax("expected '{' after array key".into())),
    }
    // Inside: `a:` then numbers.
    let mut numbers = Vec::new();
    let mut closed = false;
    while let Some(token) = tokens.get(i) {
        match token {
            Token::Num(n) => numbers.push(*n),
            Token::Ident("a") => {}
            Token::Sym(':') | Token::Sym(',') => {}
            Token::Sym('}') => {
                i += 1;
                closed = true;
                break;
            }
            other => {
                return Err(FbxError::Syntax(format!(
                    "unexpected token {other:?} inside array"
                )))
            }
        }
        i += 1;
    }
    if !closed {
        return Err(FbxError::Syntax("unterminated array".into()));
    }
    Ok((numbers, i))
}

impl FbxDoc {
    pub fn parse(bytes: &[u8]) -> Result<FbxDoc, FbxError> {
        if bytes.starts_with(BINARY_MAGIC) {
            return Err(FbxError::Binary);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| FbxError::Syntax("not UTF-8".into()))?;
        let tokens = tokenize(text)?;

        let mut positions = Vec::new();
        let mut polygons = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if let Token::Ident("Vertices") = tokens[i] {
                let (numbers, next) = read_array(&tokens, i + 1)?;
                if numbers.len() % 3 != 0 {
                    return Err(FbxError::Syntax(format!(
                        "Vertices has {} numbers, not a multiple of 3",
                        numbers.len()
                    )));
                }
                positions = numbers
                    .chunks_exact(3)
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
                    .collect();
                i = next;
                continue;
            }
            if let Token::Ident("PolygonVertexIndex") = tokens[i] {
                let (numbers, next) = read_array(&tokens, i + 1)?;
                let mut current: Vec<u32> = Vec::new();
                for n in numbers {
                    let index = n as i64;
                    if index < 0 {
                        // Last index of a polygon: stored as -(index + 1).
                        current.push((-index - 1) as u32);
                        if current.len() < 3 {
                            return Err(FbxError::OutOfRange(format!(
                                "polygon with {} vertices",
                                current.len()
                            )));
                        }
                        polygons.push(std::mem::take(&mut current));
                    } else {
                        current.push(index as u32);
                    }
                }
                if !current.is_empty() {
                    return Err(FbxError::Syntax(
                        "PolygonVertexIndex ends without a closing (negative) index".into(),
                    ));
                }
                i = next;
                continue;
            }
            i += 1;
        }

        if positions.is_empty() {
            return Err(FbxError::Syntax("no Vertices array found".into()));
        }
        if polygons.is_empty() {
            return Err(FbxError::Syntax("no PolygonVertexIndex array found".into()));
        }
        for polygon in &polygons {
            if let Some(bad) = polygon.iter().find(|&&v| v as usize >= positions.len()) {
                return Err(FbxError::OutOfRange(format!(
                    "vertex {bad} out of range 0..{}",
                    positions.len()
                )));
            }
        }
        Ok(FbxDoc { positions, polygons })
    }

    pub fn to_mesh(&self) -> Mesh {
        Mesh {
            positions: self.positions.clone(),
            faces: self.polygons.iter().map(|p| p.to_vec()).collect(),
        }
    }

    pub fn from_mesh(mesh: &Mesh) -> String {
        let mut positions = String::new();
        for (i, p) in mesh.positions.iter().enumerate() {
            if i > 0 {
                positions.push(',');
            }
            let _ = write!(positions, "{},{},{}", p[0], p[1], p[2]);
        }
        let mut indices = String::new();
        let mut first = true;
        for face in &mesh.faces {
            for (i, v) in face.iter().enumerate() {
                if !first {
                    indices.push(',');
                }
                first = false;
                if i + 1 == face.len() {
                    // Closing index is -(v + 1).
                    let _ = write!(indices, "{}", -(*v as i64) - 1);
                } else {
                    let _ = write!(indices, "{v}");
                }
            }
        }

        format!(
            "; FBX 7.4.0 project file (ASCII subset written by TSBE Studio)\n\
             FBXHeaderExtension:  {{\n\
             \tFBXHeaderVersion: 1003\n\
             \tFBXVersion: 7400\n\
             }}\n\
             Objects:  {{\n\
             \tGeometry: 1, \"Geometry::\", \"Mesh\" {{\n\
             \t\tVertices: *{vert_count} {{\n\
             \t\t\ta: {positions}\n\
             \t\t}}\n\
             \t\tPolygonVertexIndex: *{index_count} {{\n\
             \t\t\ta: {indices}\n\
             \t\t}}\n\
             \t}}\n\
             }}\n",
            vert_count = mesh.positions.len() * 3,
            index_count = mesh.faces.iter().map(Vec::len).sum::<usize>(),
        )
    }
}

pub struct FbxFeature;

impl Feature for FbxFeature {
    fn key(&self) -> &'static str {
        "studio.p6.fbx"
    }
    fn name(&self) -> &'static str {
        "FBX import / export"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["FbxDoc::parse", "FbxDoc::to_mesh", "FbxDoc::from_mesh"]
    }
    fn run(&self, c: &mut Checks) {
        let sample = "Objects: {\n\
            Geometry: 1, \"Geometry::\", \"Mesh\" {\n\
            Vertices: *12 { a: 0,0,0,1,0,0,1,1,0,0,1,0 }\n\
            PolygonVertexIndex: *8 { a: 0,1,2,-4,0,3,2,-2 }\n\
            }\n}";
        let doc = FbxDoc::parse(sample.as_bytes()).expect("parses");
        c.eq_usize("positions", doc.positions.len(), 4);
        c.eq_usize("polygons", doc.polygons.len(), 2);
        c.eq_usize("quad corners", doc.polygons[0].len(), 4);
        // -4 closes at vertex 3, -2 closes at vertex 1.
        c.eq_usize("closing index 1", doc.polygons[0][3] as usize, 3);
        c.eq_usize("closing index 2", doc.polygons[1][3] as usize, 1);
        let mesh = doc.to_mesh();
        c.eq_usize("mesh faces", mesh.face_count(), 2);
        c.eq_usize("mesh triangles", mesh.triangles().len(), 4);

        // Binary FBX is refused with a message that says what to do.
        let mut binary = BINARY_MAGIC.to_vec();
        binary.extend_from_slice(&[0u8; 32]);
        c.ok("binary rejected", FbxDoc::parse(&binary) == Err(FbxError::Binary));

        // Out-of-range vertices are an error, not a panic.
        let bad = "Vertices: *6 { a: 0,0,0,1,0,0 }\nPolygonVertexIndex: *3 { a: 0,1,-9 }";
        c.ok("out of range rejected", FbxDoc::parse(bad.as_bytes()).is_err());

        // Open polygon (no negative terminator) is rejected.
        let open = "Vertices: *6 { a: 0,0,0,1,0,0 }\nPolygonVertexIndex: *2 { a: 0,1 }";
        c.ok("open polygon rejected", FbxDoc::parse(open.as_bytes()).is_err());

        // Export then import: geometry survives exactly.
        let cube = Mesh::cube(2.0);
        let text = FbxDoc::from_mesh(&cube);
        c.ok("export mentions geometry", text.contains("Geometry"));
        let back = FbxDoc::parse(text.as_bytes()).expect("reparse");
        c.eq_usize("round trip verts", back.positions.len(), cube.vert_count());
        c.eq_usize("round trip faces", back.polygons.len(), cube.face_count());
        let back_mesh = back.to_mesh();
        c.ok("round trip closed", back_mesh.is_closed());
        c.close("round trip area", back_mesh.area().into(), cube.area().into(), 1e-3);
        c.ok(
            "round trip polygon lengths",
            back.polygons.iter().zip(&cube.faces).all(|(a, b)| a.len() == b.len()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        FbxFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn closing_index_encoding_is_bitwise_not() {
        // FBX's own rule: closing index = ~v, i.e. -(v+1).
        for v in 0u32..8 {
            assert_eq!((-((v as i64) + 1)) as i64, !(v as i64));
        }
    }

    #[test]
    fn comments_and_whitespace_are_ignored() {
        let text = "; header\nVertices: *9\n{\n\ta: 0, 0, 0, 1, 0, 0, 0, 1, 0 ; trailing\n}\nPolygonVertexIndex: *3 { a: 0, 1, -3 }";
        let doc = FbxDoc::parse(text.as_bytes()).expect("comments");
        assert_eq!(doc.positions.len(), 3);
        assert_eq!(doc.polygons[0], vec![0, 1, 2]);
    }

    #[test]
    fn export_is_ascii_and_versioned() {
        let text = FbxDoc::from_mesh(&Mesh::cube(1.0));
        assert!(text.starts_with("; FBX 7.4.0"));
        assert!(text.contains("FBXVersion: 7400"));
    }
}
