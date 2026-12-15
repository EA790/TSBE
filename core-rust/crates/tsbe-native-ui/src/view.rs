//! A read-only snapshot of the studio, shaped for a panel layout.
//!
//! The native screen must not reach into `Session` while it paints: a click in
//! the hierarchy and the paint of that row would then fight over the same
//! borrow. Instead one snapshot is taken per frame, painted, and any command
//! the user produced is applied afterwards. The snapshot is also serialisable,
//! which is what the host logs when a frame fails to draw.

use tsbe_studio::studio_session::Session;

#[derive(Clone, Debug, PartialEq)]
pub struct NodeRow {
    pub id: u32,
    pub name: String,
    pub kind: &'static str,
    pub visible: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inspector {
    pub id: u32,
    pub name: String,
    pub kind: &'static str,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub albedo: [f32; 3],
    pub albedo_hex: String,
    pub metallic: f32,
    pub roughness: f32,
    pub vertices: usize,
    pub faces: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogRow {
    pub level: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StudioView {
    pub title: String,
    pub dirty: bool,
    pub nodes: Vec<NodeRow>,
    pub inspector: Option<Inspector>,
    pub logs: Vec<LogRow>,
    pub assets: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub selected: Option<u32>,
    /// Set by the host when the last frame could not use the GPU.
    pub renderer_note: String,
    /// Seconds of the last capture window, or zero when profiling is off.
    pub frame_ms: f32,
}

fn hex(albedo: [f32; 3]) -> String {
    let channel = |v: f32| -> u8 {
        // Materials are linear; the shell shows sRGB.
        let clamped = v.clamp(0.0, 1.0).powf(1.0 / 2.2);
        (clamped * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", channel(albedo[0]), channel(albedo[1]), channel(albedo[2]))
}

impl StudioView {
    /// Reads the session once. Never mutates it, so a paint cannot dirty the
    /// project or reorder anything.
    pub fn capture(session: &Session) -> StudioView {
        let selected = session.selection;
        let nodes = session
            .scene
            .nodes
            .iter()
            .map(|node| NodeRow {
                id: node.id,
                name: node.name.clone(),
                kind: session.kind_of(node.id),
                visible: node.visible,
                selected: Some(node.id) == selected,
            })
            .collect::<Vec<_>>();

        let inspector = selected.and_then(|id| {
            let node = session.scene.find(id)?;
            let material = session.materials.get(&id).copied().unwrap_or_default();
            let mesh = session.meshes.get(&id);
            Some(Inspector {
                id: node.id,
                name: node.name.clone(),
                kind: session.kind_of(node.id),
                translation: node.translation,
                rotation: node.rotation,
                scale: node.scale,
                albedo: material.albedo,
                albedo_hex: hex(material.albedo),
                metallic: material.metallic,
                roughness: material.roughness,
                vertices: mesh.map(|m| m.positions.len()).unwrap_or(0),
                faces: mesh.map(|m| m.faces.len()).unwrap_or(0),
            })
        });

        let triangles = session
            .meshes
            .values()
            .map(|mesh| mesh.faces.iter().map(|face| face.len().saturating_sub(2)).sum::<usize>())
            .sum();
        let vertices = session.meshes.values().map(|mesh| mesh.positions.len()).sum();

        StudioView {
            title: format!(
                "{}{}",
                session.name,
                if session.dirty { " *" } else { "" }
            ),
            dirty: session.dirty,
            nodes,
            inspector,
            logs: session
                .logs
                .iter()
                .rev()
                .take(40)
                .rev()
                .map(|line| LogRow { level: line.level, text: line.text.clone() })
                .collect(),
            assets: session.assets.len(),
            triangles,
            vertices,
            selected,
            renderer_note: String::new(),
            frame_ms: 0.0,
        }
    }

    pub fn status_line(&self) -> String {
        let selected = self
            .selected
            .and_then(|id| self.nodes.iter().find(|n| n.id == id))
            .map(|n| n.name.clone())
            .unwrap_or_else(|| "nothing selected".into());
        format!(
            "{} tris · {} verts · {} · {} asset{}",
            self.triangles,
            self.vertices,
            selected,
            self.assets,
            if self.assets == 1 { "" } else { "s" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> StudioView {
        StudioView::capture(&Session::new_project("Native check"))
    }

    #[test]
    fn capture_mirrors_the_default_project() {
        let v = view();
        assert_eq!(v.title, "Native check");
        assert!(!v.title.contains('*'), "a new project is not dirty");
        assert_eq!(v.nodes.len(), 4);
        assert_eq!(v.nodes[0].name, "Grid");
        assert_eq!(v.nodes[0].kind, "helper");
        let selected = v.selected.expect("a new project selects the cube");
        assert_eq!(v.inspector.as_ref().map(|i| i.id), Some(selected));
        assert!(v.triangles > 0 && v.vertices > 0);
        assert!(v.nodes.iter().any(|n| n.selected == (Some(n.id) == v.selected)));
    }

    #[test]
    fn inspector_reads_the_neutral_material() {
        let v = view();
        let inspector = v.inspector.as_ref().expect("cube inspector");
        assert_eq!(inspector.albedo_hex, "#b3b3ba", "neutral grey, not brass");
        assert_eq!(inspector.metallic, 0.0);
        assert!((inspector.roughness - 0.6).abs() < 1e-6);
        assert!(inspector.faces > 0);
        assert!(v.status_line().contains("tris"));
    }

    #[test]
    fn selection_and_dirty_state_follow_the_session() {
        let mut session = Session::new_project("Edits");
        let mesh = session.add_node("mesh");
        let v = StudioView::capture(&session);
        assert_eq!(v.selected, Some(mesh), "adding a mesh selects it");
        assert_eq!(v.nodes.len(), 5);
        assert!(session.dirty);

        session.selection = None;
        let empty = StudioView::capture(&session);
        assert!(empty.inspector.is_none());
        assert!(empty.status_line().contains("nothing selected"));
    }

    #[test]
    fn deleted_selection_does_not_dangle() {
        let mut session = Session::new_project("Delete");
        let cube = session.selection.expect("cube");
        assert!(session.scene.remove(cube));
        session.selection = None;
        session.materials.remove(&cube);
        session.meshes.remove(&cube);
        let v = StudioView::capture(&session);
        assert!(!v.nodes.iter().any(|n| n.id == cube));
        assert!(v.inspector.is_none(), "a removed node has no inspector");
    }

    #[test]
    fn hex_conversion_clamps_out_of_range_materials() {
        assert_eq!(hex([0.0, 0.0, 0.0]), "#000000");
        assert_eq!(hex([1.0, 1.0, 1.0]), "#ffffff");
        assert_eq!(hex([-2.0, 5.0, 0.5]), "#00ffba");
    }
}
