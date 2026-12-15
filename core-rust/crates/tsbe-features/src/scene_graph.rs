//! Scene graph, ported from `games/core/sceneGraph.ts`.
//!
//! Nodes hold a local transform; the graph resolves world transforms in one
//! pass and can walk in z-order. Visibility and z inherit from the parent,
//! which is what lets a hidden panel hide its whole subtree.
//!
//! The composition order is preserved from the TypeScript reference: the local
//! offset is rotated by the node's own rotation and the parent's rotation is
//! accumulated separately. A port that "fixed" this would move every child of a
//! rotated parent, so it stays as specified.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub scale: f64,
}

impl Default for Transform2D {
    fn default() -> Self {
        Transform2D {
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale: 1.0,
        }
    }
}

impl Transform2D {
    pub fn at(x: f64, y: f64) -> Self {
        Transform2D {
            x,
            y,
            ..Transform2D::default()
        }
    }

    pub fn scaled(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldTransform {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub scale: f64,
}

impl Default for WorldTransform {
    fn default() -> Self {
        WorldTransform {
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            scale: 1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SceneNode {
    pub id: String,
    pub transform: Transform2D,
    pub z: f64,
    pub visible: bool,
    pub parent: Option<String>,
    pub children: Vec<String>,
    pub world: WorldTransform,
    pub resolved: bool,
}

pub struct SceneGraph {
    nodes: Vec<SceneNode>,
}

impl Default for SceneGraph {
    fn default() -> Self {
        SceneGraph::new()
    }
}

impl SceneGraph {
    pub fn new() -> Self {
        SceneGraph { nodes: Vec::new() }
    }

    pub fn create(&mut self, id: &str, transform: Transform2D, z: f64) -> Result<(), String> {
        if self.index_of(id).is_some() {
            return Err(format!("duplicate node {id}"));
        }
        self.nodes.push(SceneNode {
            id: id.to_string(),
            transform,
            z,
            visible: true,
            parent: None,
            children: Vec::new(),
            world: WorldTransform::default(),
            resolved: false,
        });
        Ok(())
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.id == id)
    }

    fn require(&self, id: &str) -> Result<usize, String> {
        self.index_of(id).ok_or_else(|| format!("unknown node {id}"))
    }

    pub fn get(&self, id: &str) -> Option<&SceneNode> {
        self.index_of(id).map(|index| &self.nodes[index])
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut SceneNode> {
        match self.index_of(id) {
            Some(index) => Some(&mut self.nodes[index]),
            None => None,
        }
    }

    /// Reparents without creating cycles.
    pub fn attach(&mut self, child_id: &str, parent_id: Option<&str>) -> Result<(), String> {
        let child = self.require(child_id)?;
        if parent_id == Some(child_id) {
            return Err("a node cannot parent itself".into());
        }
        let mut cursor = parent_id.map(str::to_string);
        while let Some(id) = cursor {
            if id == child_id {
                return Err("reparenting would create a cycle".into());
            }
            let index = self.require(&id)?;
            cursor = self.nodes[index].parent.clone();
        }
        // Detach from the old parent.
        let old_parent = self.nodes[child].parent.clone();
        if let Some(old) = old_parent {
            let old_index = self.require(&old)?;
            self.nodes[old_index].children.retain(|id| id != child_id);
        }
        self.nodes[child].parent = parent_id.map(str::to_string);
        if let Some(parent) = parent_id {
            let parent_index = self.require(parent)?;
            self.nodes[parent_index].children.push(child_id.to_string());
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        let Some(index) = self.index_of(id) else { return };
        for child in self.nodes[index].children.clone() {
            self.remove(&child);
        }
        if let Some(index) = self.index_of(id) {
            if let Some(parent) = self.nodes[index].parent.clone() {
                if let Some(parent_index) = self.index_of(&parent) {
                    self.nodes[parent_index].children.retain(|child| child != id);
                }
            }
            self.nodes.remove(index);
        }
    }

    fn depth(&self, index: usize) -> f64 {
        let mut total = self.nodes[index].z;
        let mut cursor = self.nodes[index].parent.clone();
        while let Some(id) = cursor {
            if let Some(parent) = self.index_of(&id) {
                total += self.nodes[parent].z;
                cursor = self.nodes[parent].parent.clone();
            } else {
                break;
            }
        }
        total
    }

    /// Resolves world transforms, then returns node ids sorted by depth.
    pub fn resolve(&mut self) -> Vec<String> {
        let roots: Vec<usize> = (0..self.nodes.len())
            .filter(|index| self.nodes[*index].parent.is_none())
            .collect();
        let mut order: Vec<usize> = Vec::new();
        for root in roots {
            self.visit(root, WorldTransform::default(), true, &mut order);
        }
        order.sort_by(|a, b| {
            self.depth(*a)
                .partial_cmp(&self.depth(*b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        order
            .into_iter()
            .map(|index| self.nodes[index].id.clone())
            .collect()
    }

    fn visit(
        &mut self,
        index: usize,
        parent: WorldTransform,
        visible: bool,
        order: &mut Vec<usize>,
    ) {
        let node = &mut self.nodes[index];
        let cos = node.transform.rotation.cos();
        let sin = node.transform.rotation.sin();
        let scale = parent.scale * node.transform.scale;
        node.world = WorldTransform {
            x: parent.x + node.transform.x * parent.scale * cos
                - node.transform.y * parent.scale * sin,
            y: parent.y + node.transform.x * parent.scale * sin
                + node.transform.y * parent.scale * cos,
            rotation: parent.rotation + node.transform.rotation,
            scale,
        };
        node.visible = visible && node.visible;
        node.resolved = true;
        let world = node.world;
        let inherited = node.visible;
        let children = node.children.clone();
        order.push(index);
        for child in children {
            if let Some(child_index) = self.index_of(&child) {
                self.visit(child_index, world, inherited, order);
            }
        }
    }
}

pub struct SceneGraphFeature;

impl Feature for SceneGraphFeature {
    fn key(&self) -> &'static str {
        "scene-graph"
    }

    fn name(&self) -> &'static str {
        "Scene graph"
    }

    fn id(&self) -> u32 {
        4
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &["SceneGraph.create", "attach", "remove", "resolve"]
    }

    fn run(&self, c: &mut Checks) {
        let mut g = SceneGraph::new();
        g.create("root", Transform2D::at(100.0, 50.0), 0.0).unwrap();
        g.create("panel", Transform2D::at(20.0, 10.0).scaled(2.0), 0.0)
            .unwrap();
        g.create("label", Transform2D::at(5.0, 0.0), 0.0).unwrap();
        g.attach("panel", Some("root")).unwrap();
        g.attach("label", Some("panel")).unwrap();

        let order = g.resolve();
        let label = g.get("label").unwrap().clone();
        c.ok("nested node resolves", label.resolved);
        c.close("world x composes parent scale", label.world.x, 100.0 + 20.0 + 5.0 * 2.0, 1e-9);
        c.close("world scale composes", label.world.scale, 2.0, 1e-9);
        c.eq_usize("walk returns every node", order.len(), 3);

        g.get_mut("panel").unwrap().transform.rotation = std::f64::consts::FRAC_PI_2;
        g.resolve();
        let label = g.get("label").unwrap();
        c.close("rotation rotates the child", label.world.y, 50.0 + 10.0 + 10.0, 1e-6);

        g.get_mut("root").unwrap().visible = false;
        g.resolve();
        c.ok("visibility inherits", !g.get("label").unwrap().visible);

        g.get_mut("root").unwrap().visible = true;
        g.get_mut("panel").unwrap().z = 5.0;
        let sorted = g.resolve();
        let panel_at = sorted.iter().position(|id| id == "panel").unwrap_or(0);
        let root_at = sorted.iter().position(|id| id == "root").unwrap_or(0);
        c.ok("z-order sorts children above parents", panel_at > root_at);

        c.ok(
            "cycles are rejected",
            g.attach("root", Some("label")).is_err(),
        );

        g.remove("panel");
        c.ok(
            "remove drops the subtree",
            g.get("panel").is_none() && g.get("label").is_none(),
        );
    }
}
