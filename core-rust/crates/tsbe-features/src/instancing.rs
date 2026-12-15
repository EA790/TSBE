//! #66 Instancing, ported from `games/three/instancing.ts`.
//!
//! A CPU-side instance buffer: one mesh, many transforms, packed as a single
//! flat array so the host can upload it with one `bufferData` call. Removal is
//! swap-with-last, which keeps the buffer dense but reorders it; the caller is
//! told the moved index so its own handles stay valid.
//!
//! The TS original stores `Float32Array`; the port keeps `f64` because the
//! engine's simulation state is all f64. Every value the checks write is exactly
//! representable in f32, so results match the reference bit for bit.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

use crate::math3d::{identity, Mat4};

#[derive(Clone, Debug, PartialEq)]
pub struct InstanceStats {
    pub mesh: String,
    pub count: usize,
    pub capacity: usize,
    pub floats: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoveResult {
    pub removed: bool,
    pub moved_from: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstanceBatch {
    pub mesh_id: String,
    matrices: Vec<f64>,
    tints: Vec<f64>,
    used: usize,
}

impl InstanceBatch {
    pub fn new(mesh_id: &str, capacity: usize) -> Result<Self, String> {
        if mesh_id.is_empty() {
            return Err("an instance batch needs a mesh id".to_string());
        }
        if capacity < 1 {
            return Err("capacity must be at least one".to_string());
        }
        Ok(InstanceBatch {
            mesh_id: mesh_id.to_string(),
            matrices: vec![0.0; capacity * 16],
            tints: vec![1.0; capacity * 3],
            used: 0,
        })
    }

    pub fn count(&self) -> usize {
        self.used
    }

    pub fn capacity(&self) -> usize {
        self.matrices.len() / 16
    }

    pub fn full(&self) -> bool {
        self.used >= self.capacity()
    }

    /// Adds an instance and returns its index. Errors when full; call `grow`.
    pub fn add(&mut self, model: &Mat4, tint: Vec3) -> Result<usize, String> {
        if self.full() {
            return Err(format!("instance batch {} is full", self.mesh_id));
        }
        if model.iter().any(|v| !v.is_finite()) {
            return Err("an instance transform must be 16 finite numbers".to_string());
        }
        let index = self.used;
        self.write_matrix(index, model);
        self.write_tint(index, tint);
        self.used += 1;
        Ok(index)
    }

    /// `add` with the TS defaults: identity transform, white tint.
    pub fn add_default(&mut self) -> Result<usize, String> {
        self.add(&identity(), Vec3::new(1.0, 1.0, 1.0))
    }

    /// Removes by index, moving the last instance into the hole.
    pub fn remove(&mut self, index: i64) -> RemoveResult {
        if index < 0 || index as usize >= self.used {
            return RemoveResult {
                removed: false,
                moved_from: -1,
            };
        }
        let index = index as usize;
        let last = self.used - 1;
        if index != last {
            let model = self.transform_at(last as i64).unwrap_or(identity());
            let tint = self
                .tint_at(last as i64)
                .unwrap_or(Vec3::new(1.0, 1.0, 1.0));
            self.write_matrix(index, &model);
            self.write_tint(index, tint);
        }
        self.used -= 1;
        RemoveResult {
            removed: true,
            moved_from: if index != last { last as i64 } else { -1 },
        }
    }

    pub fn set_transform(&mut self, index: i64, model: &Mat4) -> Result<(), String> {
        if index < 0 || index as usize >= self.used {
            return Err(format!("no instance {index}"));
        }
        if model.iter().any(|v| !v.is_finite()) {
            return Err("an instance transform must be 16 finite numbers".to_string());
        }
        self.write_matrix(index as usize, model);
        Ok(())
    }

    /// Slice-taking variant so the "a transform is exactly 16 numbers" rule can
    /// be exercised; `Mat4` itself is fixed-size in Rust.
    pub fn set_transform_slice(&mut self, index: i64, model: &[f64]) -> Result<(), String> {
        if index < 0 || index as usize >= self.used {
            return Err(format!("no instance {index}"));
        }
        if model.len() != 16 || model.iter().any(|v| !v.is_finite()) {
            return Err("an instance transform must be 16 finite numbers".to_string());
        }
        self.write_matrix(index as usize, model.try_into().unwrap());
        Ok(())
    }

    pub fn set_tint(&mut self, index: i64, tint: Vec3) -> Result<(), String> {
        if index < 0 || index as usize >= self.used {
            return Err(format!("no instance {index}"));
        }
        self.write_tint(index as usize, tint);
        Ok(())
    }

    pub fn transform_at(&self, index: i64) -> Result<Mat4, String> {
        if index < 0 || index as usize >= self.used {
            return Err(format!("no instance {index}"));
        }
        let i = index as usize * 16;
        let mut out = [0.0; 16];
        out.copy_from_slice(&self.matrices[i..i + 16]);
        Ok(out)
    }

    pub fn tint_at(&self, index: i64) -> Result<Vec3, String> {
        if index < 0 || index as usize >= self.used {
            return Err(format!("no instance {index}"));
        }
        let i = index as usize * 3;
        Ok(Vec3::new(
            self.tints[i],
            self.tints[i + 1],
            self.tints[i + 2],
        ))
    }

    /// The first `count * 16` floats: one mat4 per live instance.
    pub fn buffer(&self) -> &[f64] {
        &self.matrices[..self.used * 16]
    }

    /// The first `count * 3` floats: one RGB tint per live instance.
    pub fn tint_buffer(&self) -> &[f64] {
        &self.tints[..self.used * 3]
    }

    /// Grows capacity, preserving live instances.
    pub fn grow(&mut self, extra: f64) {
        let extra = if extra.is_finite() { extra } else { 0.0 };
        let target = self.capacity() + (extra.floor().max(1.0) as usize);
        let mut next_matrices = vec![0.0; target * 16];
        next_matrices[..self.used * 16].copy_from_slice(&self.matrices[..self.used * 16]);
        let mut next_tints = vec![1.0; target * 3];
        next_tints[..self.used * 3].copy_from_slice(&self.tints[..self.used * 3]);
        self.matrices = next_matrices;
        self.tints = next_tints;
    }

    /// `grow` with the TS default of one current capacity.
    pub fn grow_default(&mut self) {
        self.grow(self.capacity() as f64);
    }

    pub fn clear(&mut self) {
        self.used = 0;
    }

    pub fn stats(&self) -> InstanceStats {
        InstanceStats {
            mesh: self.mesh_id.clone(),
            count: self.used,
            capacity: self.capacity(),
            floats: self.used * 16,
        }
    }

    fn write_matrix(&mut self, index: usize, model: &[f64; 16]) {
        let base = index * 16;
        self.matrices[base..base + 16].copy_from_slice(model);
    }

    fn write_tint(&mut self, index: usize, tint: Vec3) {
        let base = index * 3;
        self.tints[base] = tint.x;
        self.tints[base + 1] = tint.y;
        self.tints[base + 2] = tint.z;
    }
}

fn moved_matrix() -> Mat4 {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 4.0, 5.0, 1.0,
    ]
}

pub struct InstancingFeature;

impl Feature for InstancingFeature {
    fn key(&self) -> &'static str {
        "instancing"
    }

    fn name(&self) -> &'static str {
        "3D instancing"
    }

    fn id(&self) -> u32 {
        61
    }

    fn group(&self) -> &'static str {
        "3d"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "InstanceBatch.add",
            "remove",
            "setTransform",
            "buffer",
            "grow",
            "stats",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let identity_m = identity();
        let moved = moved_matrix();
        let mut batch = InstanceBatch::new("palisade", 2).unwrap();
        c.eq_usize("a new batch is empty", batch.count(), 0);
        c.eq_usize("capacity is respected", batch.capacity(), 2);
        c.eq_usize("an empty batch uploads nothing", batch.buffer().len(), 0);

        let first = batch.add(&identity_m, Vec3::new(1.0, 1.0, 1.0)).unwrap();
        let second = batch.add(&moved, Vec3::new(0.5, 0.25, 1.0)).unwrap();
        c.eq_usize("the first instance takes slot zero", first, 0);
        c.eq_usize("the second takes slot one", second, 1);
        c.eq_usize("adds are counted", batch.count(), 2);
        c.ok("the batch reports full", batch.full());

        c.close(
            "two instances upload 32 floats",
            batch.buffer().len() as f64,
            32.0,
            1e-9,
        );
        c.close(
            "matrices are packed in order",
            batch.buffer().get(17).copied().unwrap_or(-1.0),
            0.0,
            1e-9,
        );
        c.close(
            "the transform round-trips",
            batch.transform_at(1).map(|m| m[12]).unwrap_or(-1.0),
            3.0,
            1e-9,
        );
        c.close(
            "the tint round-trips",
            batch.tint_at(1).map(|t| t.x).unwrap_or(-1.0),
            0.5,
            1e-9,
        );

        let mut overflow = false;
        if batch.add(&identity_m, Vec3::new(1.0, 1.0, 1.0)).is_err() {
            overflow = true;
        }
        c.ok("adding past capacity throws", overflow);

        // Remove swaps the last instance into the hole.
        let removed = batch.remove(0);
        c.ok("remove reports success", removed.removed);
        c.eq_usize(
            "the last instance moved into slot zero",
            removed.moved_from.max(0) as usize,
            1,
        );
        c.eq_usize("count drops", batch.count(), 1);
        c.close(
            "the surviving instance is the moved one",
            batch.transform_at(0).map(|m| m[12]).unwrap_or(-1.0),
            3.0,
            1e-9,
        );
        c.ok(
            "removing an empty slot is harmless",
            !batch.remove(5).removed,
        );

        // The buffer shrinks to the live count.
        c.close(
            "only live instances are uploaded",
            batch.buffer().len() as f64,
            16.0,
            1e-9,
        );

        // Growth keeps live data.
        batch.grow(3.0);
        c.eq_usize("grow enlarges capacity", batch.capacity(), 5);
        c.close(
            "grow keeps the live instance",
            batch.count() as f64,
            1.0,
            1e-9,
        );
        c.close(
            "the kept transform survives growth",
            batch.transform_at(0).map(|m| m[12]).unwrap_or(-1.0),
            3.0,
            1e-9,
        );
        let third = batch.add(&moved, Vec3::new(1.0, 1.0, 1.0)).unwrap();
        c.eq_usize("new slots are appended after growth", third, 1);

        // Defaults are identity and white.
        batch.clear();
        c.eq_usize("clear empties the batch", batch.count(), 0);
        let plain = batch.add_default().unwrap();
        c.ok(
            "the default transform is identity",
            batch
                .transform_at(plain as i64)
                .map(|m| m == identity_m)
                .unwrap_or(false),
        );
        c.ok(
            "the default tint is white",
            batch
                .tint_at(plain as i64)
                .map(|t| t == Vec3::new(1.0, 1.0, 1.0))
                .unwrap_or(false),
        );

        let mut bad = false;
        if batch
            .set_transform_slice(plain as i64, &[1.0, 2.0, 3.0])
            .is_err()
        {
            bad = true;
        }
        c.ok("short transforms are rejected", bad);

        let mut empty_id = false;
        if InstanceBatch::new("", 4).is_err() {
            empty_id = true;
        }
        c.ok("a batch needs a mesh id", empty_id);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::InstancingFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
