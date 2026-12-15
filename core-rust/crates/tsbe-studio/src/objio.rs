//! OBJ import and export.
//!
//! Wavefront OBJ is old enough that every tool reads it, which is why it stays in
//! the pipeline despite glTF being better. The parser handles what exporters
//! actually emit: `v`, `vn`, `vt`, `f` with any of `v`, `v/vt`, `v//vn`,
//! `v/vt/vn`, negative (relative) indices, polygons with more than three corners,
//! `o`/`g` objects, and `mtllib` names.
//!
//! Lines are parsed with explicit error positions rather than silently skipped:
//! a file that half-loads is worse than one that fails, because the artist only
//! notices the missing half much later.

use tsbe_core::feature::{Checks, Feature};

use crate::mesh::Mesh;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjDoc {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// One face per polygon, as index triples `(v, vt, vn)` with `-1` for absent.
    pub faces: Vec<Vec<[i32; 3]>>,
    /// Source line of each face, so a bad index reports the line the artist
    /// can actually find.
    pub face_lines: Vec<usize>,
    pub objects: Vec<String>,
    pub material_libraries: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ObjError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl ObjDoc {
    /// Parse OBJ text. `line` counts from 1, as an editor does.
    pub fn parse(text: &str) -> Result<ObjDoc, ObjError> {
        let mut doc = ObjDoc::default();
        let mut current_object: Option<String> = None;

        for (index, raw) in text.lines().enumerate() {
            let line_no = index + 1;
            let line = match raw.find('#') {
                Some(i) => &raw[..i],
                None => raw,
            }
            .trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let tag = parts.next().unwrap_or("");
            match tag {
                "v" => doc.positions.push(parse_xyz(parts, line_no)?),
                "vn" => doc.normals.push(parse_xyz(parts, line_no)?),
                "vt" => {
                    let u = parse_f(parts.next(), line_no, "u")?;
                    let v = parts.next().map(|t| parse_f(Some(t), line_no, "v")).transpose()?.unwrap_or(0.0);
                    doc.uvs.push([u, v]);
                }
                "f" => {
                    let mut face = Vec::new();
                    for token in parts {
                        face.push(parse_corner(token, line_no)?);
                    }
                    if face.len() < 3 {
                        return Err(ObjError {
                            line: line_no,
                            message: format!("face has {} corners, need at least 3", face.len()),
                        });
                    }
                    doc.faces.push(face);
                    doc.face_lines.push(line_no);
                }
                "o" | "g" => {
                    let name = parts.collect::<Vec<_>>().join(" ");
                    let name = if name.is_empty() { "unnamed".to_string() } else { name };
                    if !doc.objects.contains(&name) {
                        doc.objects.push(name.clone());
                    }
                    current_object = Some(name);
                }
                "mtllib" => doc.material_libraries.extend(parts.map(str::to_string)),
                // Most other tags (s, usemtl, l, p) do not affect geometry here.
                _ => {}
            }
        }
        let _ = current_object;
        Ok(doc)
    }

    /// Convert to the engine's n-gon mesh, resolving relative indices.
    pub fn to_mesh(&self) -> Result<Mesh, ObjError> {
        let mut positions = Vec::with_capacity(self.positions.len());
        positions.extend_from_slice(&self.positions);
        let mut faces = Vec::with_capacity(self.faces.len());
        for (fi, face) in self.faces.iter().enumerate() {
            let mut out = Vec::with_capacity(face.len());
            for corner in face {
                let v = resolve(corner[0], self.positions.len()).ok_or_else(|| ObjError {
                    line: self.face_lines.get(fi).copied().unwrap_or(fi + 1),
                    message: format!("vertex index {} out of range", corner[0]),
                })?;
                out.push(v as u32);
            }
            faces.push(out);
        }
        Ok(Mesh { positions, faces })
    }

    /// Serialise a mesh. Only positions and faces are written; normals are left
    /// out deliberately so a re-import recomputes them instead of trusting stale
    /// data, which is the usual cause of black shading after a round trip.
    pub fn from_mesh(mesh: &Mesh, name: &str) -> String {
        let mut out = String::new();
        out.push_str("# exported by TSBE Studio\n");
        out.push_str(&format!("o {}\n", sanitise(name)));
        for p in &mesh.positions {
            out.push_str(&format!("v {} {} {}\n", num(p[0]), num(p[1]), num(p[2])));
        }
        for face in &mesh.faces {
            out.push('f');
            for v in face {
                // OBJ is 1-based.
                out.push_str(&format!(" {}", v + 1));
            }
            out.push('\n');
        }
        out
    }
}

/// Signed index to zero-based, or `None` when out of range.
fn resolve(index: i32, count: usize) -> Option<usize> {
    if index > 0 {
        let zero = index as usize - 1;
        (zero < count).then_some(zero)
    } else if index < 0 {
        let from_end = count as i64 + index as i64;
        (from_end >= 0).then_some(from_end as usize)
    } else {
        None
    }
}

fn parse_f(token: Option<&str>, line: usize, what: &str) -> Result<f32, ObjError> {
    token
        .ok_or_else(|| ObjError {
            line,
            message: format!("missing {what}"),
        })?
        .parse::<f32>()
        .map_err(|_| ObjError {
            line,
            message: format!("{what} is not a number: {:?}", token.unwrap_or("")),
        })
}

fn parse_xyz<'a>(mut parts: impl Iterator<Item = &'a str>, line: usize) -> Result<[f32; 3], ObjError> {
    let x = parse_f(parts.next(), line, "x")?;
    let y = parse_f(parts.next(), line, "y")?;
    let z = parts.next().map(|t| parse_f(Some(t), line, "z")).transpose()?.unwrap_or(0.0);
    Ok([x, y, z])
}

fn parse_corner(token: &str, line: usize) -> Result<[i32; 3], ObjError> {
    let mut out = [-1i32; 3];
    for (slot, piece) in token.split('/').take(3).enumerate() {
        if piece.is_empty() {
            continue;
        }
        out[slot] = piece.parse::<i32>().map_err(|_| ObjError {
            line,
            message: format!("bad index {piece:?} in corner {token:?}"),
        })?;
    }
    if out[0] == 0 {
        return Err(ObjError {
            line,
            message: format!("corner {token:?} has no vertex index"),
        });
    }
    Ok(out)
}

fn num(v: f32) -> String {
    // Six decimals then trim: enough for millimetre precision, no exponent noise.
    let s = format!("{v:.6}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitise(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect()
}

pub struct ObjFeature;

impl Feature for ObjFeature {
    fn key(&self) -> &'static str {
        "studio.p6.obj"
    }
    fn name(&self) -> &'static str {
        "OBJ import / export"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["ObjDoc::parse", "ObjDoc::to_mesh", "ObjDoc::from_mesh"]
    }
    fn run(&self, c: &mut Checks) {
        let text = "\
# a quad and a triangle\n\
v 0 0 0\n\
v 1 0 0\n\
v 1 1 0\n\
v 0 1 0\n\
v 2 0 0\n\
f 1 2 3 4\n\
f 2 5 3\n";
        let doc = ObjDoc::parse(text).expect("parses");
        c.eq_usize("positions", doc.positions.len(), 5);
        c.eq_usize("faces", doc.faces.len(), 2);
        c.eq_usize("quad corners", doc.faces[0].len(), 4);
        let mesh = doc.to_mesh().expect("mesh");
        c.eq_usize("mesh faces", mesh.face_count(), 2);
        c.eq_usize("mesh tris", mesh.triangles().len(), 3); // quad -> 2, tri -> 1

        // Relative (negative) indices.
        let rel = ObjDoc::parse("v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n").expect("relative");
        let rel_mesh = rel.to_mesh().expect("relative mesh");
        c.eq_usize("relative face", rel_mesh.faces[0][0] as usize, 0);

        // v/vt/vn corners parse and the normal/uv counts are kept.
        let full = ObjDoc::parse(
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n",
        )
        .expect("full corners");
        c.eq_usize("uvs", full.uvs.len(), 3);
        c.eq_usize("normals", full.normals.len(), 1);
        c.eq_usize("full corner index", full.faces[0][1][0] as usize, 2);

        // Comments and blank lines are ignored.
        let commented = ObjDoc::parse("# header\n\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3 # trailing\n")
            .expect("comments");
        c.eq_usize("comment faces", commented.faces.len(), 1);

        // Errors carry a line number.
        let err = ObjDoc::parse("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n")
            .expect("parses")
            .to_mesh()
            .expect_err("out of range");
        c.eq_usize("error line", err.line, 4);
        let bad = ObjDoc::parse("v 0 0 0\nf 1 2\n").expect_err("degenerate");
        c.eq_usize("degenerate line", bad.line, 2);

        // Export round-trips through the parser.
        let cube = Mesh::cube(2.0);
        let exported = ObjDoc::from_mesh(&cube, "test cube");
        let back = ObjDoc::parse(&exported).expect("reparse");
        c.eq_usize("round trip verts", back.positions.len(), cube.vert_count());
        c.eq_usize("round trip faces", back.faces.len(), cube.face_count());
        let back_mesh = back.to_mesh().expect("reimport");
        c.ok("round trip closed", back_mesh.is_closed());
        c.close("round trip area", back_mesh.area().into(), cube.area().into(), 1e-4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsbe_core::feature::{Checks, Feature};

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        ObjFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn export_uses_one_based_indices() {
        let mesh = Mesh::cube(1.0);
        let text = ObjDoc::from_mesh(&mesh, "cube");
        assert!(text.contains("f 1 4 3 2"), "{text}");
        assert!(!text.contains("f 0 "), "indices must be 1-based");
    }

    #[test]
    fn negative_index_resolves_from_end() {
        assert_eq!(resolve(-1, 8), Some(7));
        assert_eq!(resolve(-8, 8), Some(0));
        assert_eq!(resolve(-9, 8), None);
        assert_eq!(resolve(0, 8), None);
    }
}
