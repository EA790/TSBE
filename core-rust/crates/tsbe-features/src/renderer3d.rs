//! 3D renderer submission layer, ported from `games/three/renderer3d.ts`.
//!
//! The engine does not call WebGL directly. It builds a frame as a list of draw
//! calls, sorted so state changes are minimal and equal meshes are merged into
//! one instanced draw. The host walks the list with its own GL context.

use crate::math3d::{identity, Mat4};
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct MeshData {
    pub id: String,
    /// Position triples, local space.
    pub positions: Vec<f64>,
    pub indices: Vec<usize>,
    pub material: String,
}

#[derive(Clone, Debug)]
pub struct DrawCall {
    pub mesh: String,
    pub material: String,
    /// One model matrix per instance.
    pub instances: Vec<Mat4>,
    pub triangles: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    pub submitted: usize,
    pub drawn: usize,
    pub instances: usize,
    pub triangles: usize,
    pub calls: usize,
    pub culled: usize,
}

pub struct Renderer3D {
    meshes: Vec<MeshData>,
    pending: Vec<(usize, Mat4)>,
    visible: bool,
    pub frame: usize,
    /// Called with the final list; the host issues GL commands here.
    pub on_flush: Option<Box<dyn FnMut(&[DrawCall])>>,
    last_stats: FrameStats,
}

impl Default for Renderer3D {
    fn default() -> Self {
        Renderer3D {
            meshes: Vec::new(),
            pending: Vec::new(),
            visible: true,
            frame: 0,
            on_flush: None,
            last_stats: FrameStats::default(),
        }
    }
}

impl Renderer3D {
    pub fn new() -> Self {
        Renderer3D::default()
    }

    /// Registers a mesh. Returns `Err` on duplicate ids, partial triangles or
    /// indices past the vertex list (the TS original throws).
    pub fn register(&mut self, mesh: MeshData) -> Result<(), String> {
        if self.meshes.iter().any(|m| m.id == mesh.id) {
            return Err(format!("duplicate mesh {}", mesh.id));
        }
        if mesh.positions.len() % 3 != 0 {
            return Err(format!("mesh {} has a partial position", mesh.id));
        }
        if mesh.indices.len() % 3 != 0 {
            return Err(format!("mesh {} has a partial triangle", mesh.id));
        }
        let vertices = mesh.positions.len() / 3;
        if mesh.indices.iter().any(|&i| i >= vertices) {
            return Err(format!("mesh {} indexes a missing vertex", mesh.id));
        }
        self.meshes.push(mesh);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&MeshData> {
        self.meshes.iter().find(|m| m.id == id)
    }

    pub fn begin(&mut self) {
        self.pending.clear();
        self.visible = true;
    }

    /// Queues one instance of a registered mesh.
    pub fn submit(&mut self, mesh_id: &str, model: Mat4) -> Result<(), String> {
        self.submit_raw(mesh_id, &model)
    }

    /// The TS surface accepts an arbitrary number array, so this is where a
    /// short or non-finite transform is rejected.
    pub fn submit_raw(&mut self, mesh_id: &str, model: &[f64]) -> Result<(), String> {
        if model.len() != 16 || model.iter().any(|v| !v.is_finite()) {
            return Err("model matrix must be 16 finite numbers".to_string());
        }
        let model: Mat4 = model.try_into().unwrap();
        let index = self
            .meshes
            .iter()
            .position(|m| m.id == mesh_id)
            .ok_or_else(|| format!("unknown mesh {mesh_id}"))?;
        self.pending.push((index, model));
        Ok(())
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }

    pub fn show(&mut self) {
        self.visible = true;
    }

    /// Groups equal mesh+material submissions into instanced calls and orders
    /// the calls by material then mesh.
    pub fn flush(&mut self) -> Vec<DrawCall> {
        let mut calls = if self.visible { self.bucketize() } else { Vec::new() };

        let mut instances = 0usize;
        let mut triangles = 0usize;
        for call in &calls {
            instances += call.instances.len();
            triangles += call.triangles * call.instances.len();
        }
        self.last_stats = FrameStats {
            submitted: self.pending.len(),
            drawn: if self.visible { self.pending.len() } else { 0 },
            instances,
            triangles,
            calls: calls.len(),
            culled: if self.visible { 0 } else { self.pending.len() },
        };
        self.frame += 1;
        if let Some(hook) = self.on_flush.as_mut() {
            hook(&calls);
        }
        calls
    }

    pub fn stats(&self) -> FrameStats {
        self.last_stats
    }

    /// Approximate GPU cost of the last frame, in vertices.
    pub fn vertex_load(&self) -> usize {
        self.bucketize()
            .iter()
            .map(|call| call.triangles * 3 * call.instances.len())
            .sum()
    }

    fn bucketize(&self) -> Vec<DrawCall> {
        let mut buckets: Vec<DrawCall> = Vec::new();
        for (mesh_index, model) in &self.pending {
            let mesh = &self.meshes[*mesh_index];
            if let Some(bucket) = buckets
                .iter_mut()
                .find(|b| b.material == mesh.material && b.mesh == mesh.id)
            {
                bucket.instances.push(*model);
            } else {
                buckets.push(DrawCall {
                    mesh: mesh.id.clone(),
                    material: mesh.material.clone(),
                    instances: vec![*model],
                    triangles: mesh.indices.len() / 3,
                });
            }
        }
        buckets.sort_by(|a, b| a.material.cmp(&b.material).then_with(|| a.mesh.cmp(&b.mesh)));
        buckets
    }
}

fn cube() -> MeshData {
    MeshData {
        id: "cube".to_string(),
        positions: vec![
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0,
            1.0, 1.0, 1.0, 0.0, 1.0, 1.0,
        ],
        indices: vec![
            0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 3, 2, 6, 3, 6, 7, 0, 3, 7, 0, 7, 4,
            1, 5, 6, 1, 6, 2,
        ],
        material: "stone".to_string(),
    }
}

fn glass() -> MeshData {
    MeshData { id: "pane".to_string(), material: "glass".to_string(), ..cube() }
}

pub struct Renderer3dFeature;

impl Feature for Renderer3dFeature {
    fn key(&self) -> &'static str {
        "renderer3d"
    }
    fn name(&self) -> &'static str {
        "3D renderer (WebGL submission)"
    }
    fn id(&self) -> u32 {
        50
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Renderer3D.register", "submit", "flush", "stats", "hide", "show"]
    }

    fn run(&self, c: &mut Checks) {
        let id = identity();
        let mut renderer = Renderer3D::new();
        renderer.register(cube()).unwrap();
        renderer.register(glass()).unwrap();
        c.eq_str(
            "mesh is registered",
            renderer.get("cube").map(|m| m.material.as_str()).unwrap_or(""),
            "stone",
        );

        renderer.begin();
        renderer.submit("cube", id).unwrap();
        renderer.submit("cube", id).unwrap();
        renderer.submit("pane", id).unwrap();
        let calls = renderer.flush();
        c.eq_usize("equal meshes merge into one instanced call", calls.len(), 2);
        c.eq_str(
            "calls are ordered by material",
            &calls.iter().map(|d| d.material.as_str()).collect::<Vec<_>>().join(","),
            "glass,stone",
        );
        c.eq_usize("both cube instances are in one call", calls[1].instances.len(), 2);
        c.eq_usize("a cube is twelve triangles", calls[1].triangles, 12);
        let stats = renderer.stats();
        c.eq_usize("frame stats add up (submitted)", stats.submitted, 3);
        c.eq_usize("frame stats add up (drawn)", stats.drawn, 3);
        c.eq_usize("frame stats add up (instances)", stats.instances, 3);
        c.eq_usize("frame stats add up (triangles)", stats.triangles, 36);
        c.eq_usize("frame stats add up (calls)", stats.calls, 2);
        c.eq_usize("frame stats add up (culled)", stats.culled, 0);

        renderer.begin();
        renderer.hide();
        renderer.submit("cube", id).unwrap();
        c.eq_usize("hidden layer draws nothing", renderer.flush().len(), 0);
        c.eq_usize("hidden work is reported as culled", renderer.stats().culled, 1);
        renderer.show();

        // A frame with no submissions is valid and cheap.
        renderer.begin();
        let empty = renderer.flush();
        c.eq_usize("empty frame has no calls", empty.len(), 0);
        c.eq_usize("empty frame has no triangles", renderer.stats().triangles, 0);

        renderer.begin();
        c.ok(
            "short matrices are rejected",
            renderer.submit_raw("cube", &[1.0, 0.0, 0.0]).is_err(),
        );

        renderer.begin();
        c.ok("unknown meshes are rejected", renderer.submit("dragon", id).is_err());
        c.ok("duplicate mesh ids are rejected", renderer.register(cube()).is_err());
        c.ok(
            "indexes past the vertex list are rejected",
            renderer
                .register(MeshData {
                    id: "broken".to_string(),
                    positions: vec![0.0, 0.0, 0.0],
                    indices: vec![0, 1, 2],
                    material: "x".to_string(),
                })
                .is_err(),
        );

        let flushes = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let counter = flushes.clone();
        renderer.on_flush = Some(Box::new(move |_| counter.set(counter.get() + 1)));
        renderer.begin();
        renderer.submit("cube", id).unwrap();
        renderer.flush();
        c.close(
            "the host callback runs once per flush",
            flushes.get() as f64,
            1.0,
            0.0,
        );
        c.ok("frame counter advances", renderer.frame >= 3);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::Renderer3dFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
