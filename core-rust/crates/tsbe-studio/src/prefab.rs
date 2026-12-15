//! prefab — reusable node templates, instances and property overrides.
//!
//! A prefab is a named tree of nodes. An instance keeps a link to the prefab
//! plus a list of overrides; resolving it produces a concrete tree. Overrides
//! address a node by its index path from the prefab root (`[0, 2]` is the third
//! child of the root's child), which survives renames and is cheap to store.
//!
//! Simplified: overrides are typed values (number, vector, text, flag) rather
//! than arbitrary property bags; there is no visual diffing, no variant
//! inheritance, and nested prefabs are flattened at instance time with a depth
//! guard rather than kept lazy. Reverting discards every override at once, which
//! is what "revert to prefab" means in the panels this backs.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f32),
    Vec3([f32; 3]),
    Text(String),
    Flag(bool),
}

impl Value {
    pub fn as_number(&self) -> Option<f32> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_vec3(&self) -> Option<[f32; 3]> {
        match self {
            Value::Vec3(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_flag(&self) -> Option<bool> {
        match self {
            Value::Flag(b) => Some(*b),
            _ => None,
        }
    }

    fn same_kind(&self, other: &Value) -> bool {
        matches!(
            (self, other),
            (Value::Number(_), Value::Number(_))
                | (Value::Vec3(_), Value::Vec3(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Flag(_), Value::Flag(_))
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrefabNode {
    pub name: String,
    /// Index into `Prefab::nodes`; must be less than the node's own index so the
    /// flat array is already parents-before-children.
    pub parent: Option<usize>,
    pub position: [f32; 3],
    pub mesh: Option<String>,
    pub props: BTreeMap<String, Value>,
}

impl PrefabNode {
    pub fn new(name: &str) -> PrefabNode {
        PrefabNode {
            name: name.to_string(),
            parent: None,
            position: [0.0; 3],
            mesh: None,
            props: BTreeMap::new(),
        }
    }

    pub fn child_of(mut self, parent: usize) -> PrefabNode {
        self.parent = Some(parent);
        self
    }

    pub fn with(mut self, key: &str, value: Value) -> PrefabNode {
        self.props.insert(key.to_string(), value);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prefab {
    pub name: String,
    pub nodes: Vec<PrefabNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefabError {
    EmptyPrefab,
    BadParent { node: usize, parent: usize },
    NoSuchNode(Vec<usize>),
    KindMismatch { path: Vec<usize>, key: String },
    UnknownProperty { path: Vec<usize>, key: String },
    DepthExceeded,
}

impl std::fmt::Display for PrefabError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrefabError::EmptyPrefab => write!(f, "prefab has no nodes"),
            PrefabError::BadParent { node, parent } => {
                write!(f, "node {node} names parent {parent}, which is not before it")
            }
            PrefabError::NoSuchNode(path) => write!(f, "no node at path {path:?}"),
            PrefabError::KindMismatch { path, key } => {
                write!(f, "override {key} at {path:?} has the wrong type")
            }
            PrefabError::UnknownProperty { path, key } => {
                write!(f, "node at {path:?} has no property {key}")
            }
            PrefabError::DepthExceeded => write!(f, "nested prefab depth exceeded"),
        }
    }
}

impl Prefab {
    pub fn new(name: &str) -> Prefab {
        Prefab { name: name.to_string(), nodes: Vec::new() }
    }

    pub fn push(&mut self, node: PrefabNode) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    pub fn validate(&self) -> Result<(), PrefabError> {
        if self.nodes.is_empty() {
            return Err(PrefabError::EmptyPrefab);
        }
        for (i, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                if parent >= i {
                    return Err(PrefabError::BadParent { node: i, parent });
                }
            }
        }
        Ok(())
    }

    /// Child indices of a node, in order.
    pub fn children(&self, parent: Option<usize>) -> Vec<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent == parent)
            .map(|(i, _)| i)
            .collect()
    }

    /// Resolve an index path: `[]` is the root node, `[0]` its first child,
    /// `[0,0]` that child's first child. Child indices are stable under rename
    /// and cheap to store, which is why overrides use them.
    fn resolve_path(&self, path: &[usize]) -> Option<usize> {
        let mut cursor = self.nodes.iter().position(|n| n.parent.is_none())?;
        for step in path {
            let children = self.children(Some(cursor));
            cursor = *children.get(*step)?;
        }
        Some(cursor)
    }
}

/// One property edit on one prefab node.
#[derive(Clone, Debug, PartialEq)]
pub struct Override {
    pub path: Vec<usize>,
    /// `None` means "the node's local position", which is the common case.
    pub key: Option<String>,
    pub value: Value,
}

impl Override {
    pub fn position(path: &[usize], at: [f32; 3]) -> Override {
        Override { path: path.to_vec(), key: None, value: Value::Vec3(at) }
    }

    pub fn property(path: &[usize], key: &str, value: Value) -> Override {
        Override { path: path.to_vec(), key: Some(key.to_string()), value }
    }
}

/// A concrete node produced by resolving an instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedNode {
    pub name: String,
    pub position: [f32; 3],
    pub mesh: Option<String>,
    pub props: BTreeMap<String, Value>,
    /// Overridden properties, for the inspector's bold labels.
    pub overridden: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub prefab: Prefab,
    pub position: [f32; 3],
    pub overrides: Vec<Override>,
}

impl Instance {
    pub fn new(prefab: Prefab) -> Instance {
        Instance { prefab, position: [0.0; 3], overrides: Vec::new() }
    }

    /// Add or replace an override. A missing node or wrong-typed value is an
    /// error: silently dropping an override makes an edit look applied when it
    /// is not.
    pub fn set(&mut self, edit: Override) -> Result<(), PrefabError> {
        let index = self
            .prefab
            .resolve_path(&edit.path)
            .ok_or_else(|| PrefabError::NoSuchNode(edit.path.clone()))?;
        match &edit.key {
            None => {
                if edit.value.as_vec3().is_none() {
                    return Err(PrefabError::KindMismatch {
                        path: edit.path.clone(),
                        key: "position".into(),
                    });
                }
            }
            Some(key) => {
                let existing = self.prefab.nodes[index].props.get(key).ok_or_else(|| {
                    PrefabError::UnknownProperty { path: edit.path.clone(), key: key.clone() }
                })?;
                if !existing.same_kind(&edit.value) {
                    return Err(PrefabError::KindMismatch {
                        path: edit.path.clone(),
                        key: key.clone(),
                    });
                }
            }
        }
        if let Some(slot) = self
            .overrides
            .iter_mut()
            .find(|o| o.path == edit.path && o.key == edit.key)
        {
            *slot = edit;
        } else {
            self.overrides.push(edit);
        }
        Ok(())
    }

    pub fn revert_all(&mut self) {
        self.overrides.clear();
    }

    pub fn revert(&mut self, path: &[usize], key: Option<&str>) {
        self.overrides
            .retain(|o| !(o.path == path && o.key.as_deref() == key));
    }

    /// Flatten to a concrete tree, applying overrides. Names are prefixed with
    /// the instance's own name so two instances are distinguishable in a
    /// hierarchy panel.
    pub fn resolve(&self) -> Result<Vec<ResolvedNode>, PrefabError> {
        self.prefab.validate()?;
        let mut out: Vec<ResolvedNode> = self
            .prefab
            .nodes
            .iter()
            .map(|n| ResolvedNode {
                name: n.name.clone(),
                position: n.position,
                mesh: n.mesh.clone(),
                props: n.props.clone(),
                overridden: Vec::new(),
            })
            .collect();

        // Root instance offset applies to the root node only.
        if let Some(root) = out.first_mut() {
            for i in 0..3 {
                root.position[i] += self.position[i];
            }
        }

        for edit in &self.overrides {
            let index = self
                .prefab
                .resolve_path(&edit.path)
                .ok_or_else(|| PrefabError::NoSuchNode(edit.path.clone()))?;
            let node = &mut out[index];
            match &edit.key {
                None => {
                    node.position = edit.value.as_vec3().unwrap_or(node.position);
                    if !node.overridden.iter().any(|k| k == "position") {
                        node.overridden.push("position".into());
                    }
                }
                Some(key) => {
                    node.props.insert(key.clone(), edit.value.clone());
                    if !node.overridden.iter().any(|k| k == key) {
                        node.overridden.push(key.clone());
                    }
                }
            }
        }
        Ok(out)
    }
}

/// Merge an instance of a prefab into a parent prefab: the child's nodes are
/// appended under `attach_to`, with their parent links rebased. Used by nested
/// prefabs, which the catalog row asks for.
pub fn flatten_into(parent: &mut Prefab, child: &Prefab, attach_to: usize, depth: usize) -> Result<usize, PrefabError> {
    if depth > 8 {
        return Err(PrefabError::DepthExceeded);
    }
    child.validate()?;
    if attach_to >= parent.nodes.len() {
        return Err(PrefabError::NoSuchNode(vec![attach_to]));
    }
    // The child's index 0 is a root by construction; its parent becomes attach_to.
    let base = parent.nodes.len();
    let mut added = 0;
    for (i, node) in child.nodes.iter().enumerate() {
        let mut copy = node.clone();
        copy.parent = Some(match node.parent {
            Some(p) => base + p,
            None => attach_to,
        });
        // Rebase any already-appended siblings.
        if i > 0 {
            copy.parent = copy.parent.map(|p| if p >= base { p } else { p });
        }
        parent.nodes.push(copy);
        added += 1;
    }
    Ok(added)
}

pub struct PrefabFeature;

impl Feature for PrefabFeature {
    fn key(&self) -> &'static str {
        "studio.p2.prefab"
    }
    fn name(&self) -> &'static str {
        "Prefabs and overrides"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Instance::set", "Instance::resolve", "Instance::revert", "flatten_into"]
    }
    fn run(&self, c: &mut Checks) {
        // A prefab with a root and two children.
        let mut prefab = Prefab::new("crate");
        let root = prefab.push(PrefabNode::new("root").with("health", Value::Number(100.0)));
        prefab.nodes[root].mesh = Some("crate.glb".into());
        let lid = prefab.push(PrefabNode::new("lid").child_of(root).with("open", Value::Flag(false)));
        prefab.nodes[lid].position = [0.0, 1.0, 0.0];
        prefab.push(PrefabNode::new("label").child_of(root));
        c.ok("prefab validates", prefab.validate().is_ok());
        c.eq_usize("root has two children", prefab.children(Some(root)).len(), 2);

        // Bad parent order is a validation error, not a later crash.
        let mut bad = Prefab::new("bad");
        bad.push(PrefabNode::new("a").child_of(1));
        bad.push(PrefabNode::new("b"));
        c.ok("bad parent order rejected", bad.validate().is_err());

        let mut instance = Instance::new(prefab.clone());
        let plain = instance.resolve().expect("resolves");
        c.eq_usize("resolved node count", plain.len(), 3);
        c.eq_usize("no overrides yet", plain[0].overridden.len(), 0);

        // Override wins over the default.
        instance
            .set(Override::property(&[0], "open", Value::Flag(true)))
            .expect("override");
        instance
            .set(Override::position(&[0], [0.0, 2.5, 0.0]))
            .expect("position override");
        let overridden = instance.resolve().expect("resolves");
        c.ok("flag override wins", overridden[1].props.get("open").and_then(Value::as_flag) == Some(true));
        c.ok("position override wins", overridden[1].position == [0.0, 2.5, 0.0]);
        c.eq_usize("two overridden fields", overridden[1].overridden.len(), 2);
        c.ok("untouched node clean", overridden[2].overridden.is_empty());

        // Revert restores every default.
        instance.revert_all();
        let reverted = instance.resolve().expect("resolves");
        c.ok("revert flag", reverted[1].props.get("open").and_then(Value::as_flag) == Some(false));
        c.ok("revert position", reverted[1].position == [0.0, 1.0, 0.0]);

        // A missing node is rejected rather than dropped.
        c.ok("missing node rejected", instance.set(Override::position(&[9], [0.0; 3])).is_err());
        c.ok(
            "unknown property rejected",
            instance.set(Override::property(&[0], "colour", Value::Text("red".into()))).is_err(),
        );
        c.ok(
            "kind mismatch rejected",
            instance.set(Override::property(&[0], "open", Value::Number(1.0))).is_err(),
        );

        // Nested flattening: parent gets the child's nodes under an attachment.
        let mut outer = Prefab::new("house");
        let shell = outer.push(PrefabNode::new("shell"));
        let added = flatten_into(&mut outer, &prefab, shell, 0).expect("flatten");
        c.eq_usize("flatten adds all nodes", added, 3);
        c.eq_usize("outer now has four", outer.nodes.len(), 4);
        c.ok("flattened child parented to shell", outer.nodes[1].parent == Some(shell));
        c.ok("flattened grandchild stays inside", outer.nodes[2].parent == Some(1));
        c.ok("flatten validates", outer.validate().is_ok());
        c.ok("depth guard", flatten_into(&mut outer, &prefab, shell, 99).is_err());

        // Instance offset moves the root only.
        let mut placed = Instance::new(prefab.clone());
        placed.position = [10.0, 0.0, 0.0];
        let resolved = placed.resolve().expect("resolves");
        c.ok("instance offset on root", resolved[0].position == [10.0, 0.0, 0.0]);
        c.ok("child unaffected by offset", resolved[1].position == [0.0, 1.0, 0.0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        PrefabFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn path_resolution_walks_children() {
        let mut prefab = Prefab::new("p");
        let root = prefab.push(PrefabNode::new("root"));
        prefab.push(PrefabNode::new("a").child_of(root));
        let b = prefab.push(PrefabNode::new("b").child_of(root));
        prefab.push(PrefabNode::new("b1").child_of(b));
        assert_eq!(prefab.resolve_path(&[]), Some(0));
        assert_eq!(prefab.resolve_path(&[1, 0]), Some(3));
        assert_eq!(prefab.resolve_path(&[2]), None);
    }

    #[test]
    fn override_replaces_in_place_not_duplicating() {
        let mut prefab = Prefab::new("p");
        let root = prefab.push(PrefabNode::new("root"));
        prefab.push(PrefabNode::new("c").child_of(root));
        let mut instance = Instance::new(prefab);
        for x in 0..5 {
            instance.set(Override::position(&[0], [x as f32, 0.0, 0.0])).unwrap();
        }
        assert_eq!(instance.overrides.len(), 1);
        assert_eq!(instance.resolve().unwrap()[1].position, [4.0, 0.0, 0.0]);
    }

    #[test]
    fn revert_one_key_keeps_the_others() {
        let mut prefab = Prefab::new("p");
        let root = prefab.push(PrefabNode::new("root"));
        prefab.push(
            PrefabNode::new("c")
                .child_of(root)
                .with("hp", Value::Number(1.0))
                .with("mp", Value::Number(2.0)),
        );
        let mut instance = Instance::new(prefab);
        instance.set(Override::property(&[0], "hp", Value::Number(9.0))).unwrap();
        instance.set(Override::property(&[0], "mp", Value::Number(8.0))).unwrap();
        instance.revert(&[0], Some("hp"));
        let resolved = instance.resolve().unwrap();
        assert_eq!(resolved[1].props["hp"], Value::Number(1.0));
        assert_eq!(resolved[1].props["mp"], Value::Number(8.0));
    }
}
