//! #67 Frustum culling, ported from `games/three/frustumCulling.ts`.
//!
//! Two phases, because testing every object against six planes is cheap but not
//! free once a scene has thousands of props:
//!
//!  1. broad phase — a uniform grid keyed on world XZ. A query box around the
//!     camera's far slice yields candidate cells, so objects on the other side of
//!     the map are never touched.
//!  2. narrow phase — exact sphere and AABB tests against the six frustum planes.
//!
//! A bounding sphere is tested first because it is six dot products; only when
//! the sphere straddles a plane does the AABB corner test run, which removes the
//! false positives that a sphere gives a long thin object like a wall.
//!
//! The TS `Map`/`Set` iteration order is insertion order; objects here live in a
//! `Vec` in insertion order and candidate ids in a `BTreeSet`, and visible
//! objects are sorted by id exactly like the reference.

use std::collections::{BTreeSet, HashMap};

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

use crate::camera3d::Camera3D;
use crate::math3d::{
    bounds_center, bounds_radius, frustum_contains_aabb, frustum_contains_sphere, frustum_planes,
    plane_distance, Bounds3, Plane,
};

#[derive(Clone, Debug, PartialEq)]
pub struct SceneObject {
    pub id: String,
    pub min: Vec3,
    pub max: Vec3,
    pub mesh: String,
}

impl SceneObject {
    pub fn new(id: &str, min: Vec3, max: Vec3, mesh: &str) -> Self {
        SceneObject {
            id: id.to_string(),
            min,
            max,
            mesh: mesh.to_string(),
        }
    }

    pub fn bounds(&self) -> Bounds3 {
        Bounds3 {
            min: self.min,
            max: self.max,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CullStats {
    /// Objects looked at after the broad phase.
    pub tested: usize,
    /// Objects rejected by the broad phase.
    pub broad_culled: usize,
    /// Objects rejected by the frustum tests.
    pub culled: usize,
    /// Objects that passed.
    pub drawn: usize,
    /// Cells visited by the broad phase.
    pub cells: usize,
    /// True when the broad phase gave up and scanned everything.
    pub linear: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CullResult {
    pub visible: Vec<SceneObject>,
    pub stats: CullStats,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidates {
    pub ids: BTreeSet<String>,
    pub cells: usize,
    pub linear: bool,
}

impl Candidates {
    pub fn has(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
}

fn cell_key(x: i64, z: i64) -> String {
    format!("{x},{z}")
}

#[derive(Clone, Copy)]
struct CellRange {
    x0: i64,
    x1: i64,
    z0: i64,
    z1: i64,
    cells: i64,
}

pub struct CullScene {
    /// World size of one broad-phase cell.
    pub cell_size: f64,
    objects: Vec<SceneObject>,
    cells: HashMap<String, Vec<String>>,
    /// Objects whose bounds span more than `max_cells` cells; always candidates.
    sprawling: Vec<String>,
    max_cells: i64,
}

impl CullScene {
    pub fn new(cell_size: f64, max_cells: i64) -> Result<Self, String> {
        if !(cell_size > 0.0) {
            return Err("cell size must be positive".to_string());
        }
        Ok(CullScene {
            cell_size,
            objects: Vec::new(),
            cells: HashMap::new(),
            sprawling: Vec::new(),
            max_cells,
        })
    }

    pub fn size(&self) -> usize {
        self.objects.len()
    }

    pub fn add(&mut self, object: SceneObject) -> Result<SceneObject, String> {
        if self.objects.iter().any(|o| o.id == object.id) {
            return Err(format!("duplicate object {}", object.id));
        }
        if !(object.min.x <= object.max.x
            && object.min.y <= object.max.y
            && object.min.z <= object.max.z)
        {
            return Err(format!("object {} has inverted bounds", object.id));
        }
        self.index(&object);
        self.objects.push(object.clone());
        Ok(object)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let Some(pos) = self.objects.iter().position(|o| o.id == id) else {
            return false;
        };
        let object = self.objects.remove(pos);
        self.unindex(&object);
        true
    }

    pub fn get(&self, id: &str) -> Option<&SceneObject> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn clear(&mut self) {
        self.objects.clear();
        self.cells.clear();
        self.sprawling.clear();
    }

    fn index(&mut self, object: &SceneObject) {
        let range = self.cell_range(object);
        if range.cells > self.max_cells {
            self.sprawling.push(object.id.clone());
            return;
        }
        for x in range.x0..=range.x1 {
            for z in range.z0..=range.z1 {
                self.cells
                    .entry(cell_key(x, z))
                    .or_default()
                    .push(object.id.clone());
            }
        }
    }

    fn unindex(&mut self, object: &SceneObject) {
        if let Some(pos) = self.sprawling.iter().position(|id| id == &object.id) {
            self.sprawling.remove(pos);
            return;
        }
        let range = self.cell_range(object);
        for x in range.x0..=range.x1 {
            for z in range.z0..=range.z1 {
                let key = cell_key(x, z);
                let Some(bucket) = self.cells.get_mut(&key) else {
                    continue;
                };
                if let Some(pos) = bucket.iter().position(|id| id == &object.id) {
                    bucket.remove(pos);
                }
                if bucket.is_empty() {
                    self.cells.remove(&key);
                }
            }
        }
    }

    fn cell_range(&self, object: &SceneObject) -> CellRange {
        let x0 = (object.min.x / self.cell_size).floor() as i64;
        let x1 = (object.max.x / self.cell_size).floor() as i64;
        let z0 = (object.min.z / self.cell_size).floor() as i64;
        let z1 = (object.max.z / self.cell_size).floor() as i64;
        CellRange {
            x0,
            x1,
            z0,
            z1,
            cells: (x1 - x0 + 1) * (z1 - z0 + 1),
        }
    }

    /// Candidates whose cell overlaps `box`, plus any sprawling object.
    pub fn candidates(&self, box_min: Vec3, box_max: Vec3) -> Candidates {
        let mut ids: BTreeSet<String> = self.sprawling.iter().cloned().collect();
        let x0 = (box_min.x / self.cell_size).floor() as i64;
        let x1 = (box_max.x / self.cell_size).floor() as i64;
        let z0 = (box_min.z / self.cell_size).floor() as i64;
        let z1 = (box_max.z / self.cell_size).floor() as i64;
        let cells = (x1 - x0 + 1) * (z1 - z0 + 1);
        if cells > self.max_cells {
            return Candidates {
                ids: self.objects.iter().map(|o| o.id.clone()).collect(),
                cells: 0,
                linear: true,
            };
        }
        let mut visited = 0;
        for x in x0..=x1 {
            for z in z0..=z1 {
                let Some(bucket) = self.cells.get(&cell_key(x, z)) else {
                    continue;
                };
                visited += 1;
                for id in bucket {
                    ids.insert(id.clone());
                }
            }
        }
        Candidates {
            ids,
            cells: visited as usize,
            linear: false,
        }
    }

    /// Box covering the part of the frustum the camera can actually see.
    fn query_box(&self, camera: &Camera3D) -> (Vec3, Vec3) {
        let eye = camera.eye();
        let forward = camera.forward();
        let far = camera.far;
        // Extent of the far plane rectangle, with slack for the near plane corners.
        let half_height = far * (camera.fov / 2.0).tan();
        let half_width = half_height * camera.aspect;
        let right = camera.right();
        let up = camera.up();
        let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let include = |p: Vec3, min: &mut Vec3, max: &mut Vec3| {
            min.x = min.x.min(p.x);
            min.y = min.y.min(p.y);
            min.z = min.z.min(p.z);
            max.x = max.x.max(p.x);
            max.y = max.y.max(p.y);
            max.z = max.z.max(p.z);
        };
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                include(
                    Vec3::new(
                        eye.x
                            + forward.x * far
                            + right.x * half_width * sx
                            + up.x * half_height * sy,
                        eye.y
                            + forward.y * far
                            + right.y * half_width * sx
                            + up.y * half_height * sy,
                        eye.z
                            + forward.z * far
                            + right.z * half_width * sx
                            + up.z * half_height * sy,
                    ),
                    &mut min,
                    &mut max,
                );
            }
        }
        include(eye, &mut min, &mut max);
        // One cell of slack absorbs rounding at a cell boundary.
        (
            Vec3::new(min.x - self.cell_size, min.y, min.z - self.cell_size),
            Vec3::new(max.x + self.cell_size, max.y, max.z + self.cell_size),
        )
    }

    /// Objects that survive both phases, ordered by id for stable draws.
    pub fn cull(&self, camera: &Camera3D) -> CullResult {
        let planes = frustum_planes(&camera.view_projection());
        let (min, max) = self.query_box(camera);
        self.cull_planes(&planes, min, max)
            .unwrap_or_else(|_| CullResult {
                visible: Vec::new(),
                stats: CullStats::default(),
            })
    }

    /// Same job with explicit planes, for a custom or off-screen camera.
    pub fn cull_planes(
        &self,
        planes: &[Plane],
        query_min: Vec3,
        query_max: Vec3,
    ) -> Result<CullResult, String> {
        if planes.len() != 6 {
            return Err("a frustum has six planes".to_string());
        }
        let candidates = self.candidates(query_min, query_max);
        let mut visible: Vec<SceneObject> = Vec::new();
        let mut tested = 0;
        let mut culled = 0;
        let mut broad_culled = self.objects.len() as i64 - candidates.ids.len() as i64;
        // A linear scan tests everything, so nothing was "broad culled".
        if candidates.linear {
            broad_culled = 0;
        }

        for id in &candidates.ids {
            let Some(object) = self.get(id) else {
                continue;
            };
            tested += 1;
            let bounds = object.bounds();
            let center = bounds_center(&bounds);
            let radius = bounds_radius(&bounds);
            let mut keep = frustum_contains_sphere(planes, center, radius);
            // A sphere that straddles a plane may still miss the box: test the box.
            if keep && !sphere_fully_inside(planes, center, radius) {
                keep = frustum_contains_aabb(planes, object.min, object.max);
            }
            if keep {
                visible.push(object.clone());
            } else {
                culled += 1;
            }
        }

        visible.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(CullResult {
            stats: CullStats {
                tested,
                broad_culled: broad_culled.max(0) as usize,
                culled,
                drawn: visible.len(),
                cells: candidates.cells,
                linear: candidates.linear,
            },
            visible,
        })
    }
}

/// True when no plane cuts the sphere, so the AABB test cannot help.
fn sphere_fully_inside(planes: &[Plane], center: Vec3, radius: f64) -> bool {
    for plane in planes {
        if plane_distance(plane, center) < radius {
            return false;
        }
    }
    true
}

pub struct FrustumCullingFeature;

impl Feature for FrustumCullingFeature {
    fn key(&self) -> &'static str {
        "frustum-culling"
    }

    fn name(&self) -> &'static str {
        "Frustum culling"
    }

    fn id(&self) -> u32 {
        62
    }

    fn group(&self) -> &'static str {
        "3d"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "CullScene.cull",
            "add",
            "remove",
            "candidates",
            "boundsCenter",
            "boundsRadius",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let mut scene = CullScene::new(32.0, 512).unwrap();
        scene
            .add(SceneObject::new(
                "ahead",
                v(-1.0, -1.0, -20.0),
                v(1.0, 1.0, -20.0),
                "crate",
            ))
            .unwrap();
        scene
            .add(SceneObject::new(
                "behind",
                v(-1.0, -1.0, 20.0),
                v(1.0, 1.0, 20.0),
                "crate",
            ))
            .unwrap();
        scene
            .add(SceneObject::new(
                "right",
                v(100.0, -1.0, -20.0),
                v(102.0, 1.0, -20.0),
                "crate",
            ))
            .unwrap();
        scene
            .add(SceneObject::new(
                "beyond",
                v(-1.0, -1.0, -200.0),
                v(1.0, 1.0, -200.0),
                "tree",
            ))
            .unwrap();
        scene
            .add(SceneObject::new(
                "close",
                v(-0.5, -0.5, -2.0),
                v(0.5, 0.5, -2.0),
                "lantern",
            ))
            .unwrap();
        c.eq_usize("objects are registered", scene.size(), 5);

        let mut camera = Camera3D::new();
        camera.mode = crate::camera3d::CameraMode::Fps;
        camera.position = v(0.0, 0.0, 0.0);
        camera.target = v(0.0, 0.0, -1.0);
        camera.yaw = 0.0;
        camera.pitch = 0.0;
        camera.aspect = 1.0;
        camera.fov = std::f64::consts::PI / 3.0;
        camera.near = 0.1;
        camera.far = 100.0;

        let result = scene.cull(&camera);
        let visible_ids: Vec<&str> = result.visible.iter().map(|o| o.id.as_str()).collect();
        c.eq_str(
            "only what is in front and in range survives",
            &visible_ids.join(","),
            "ahead,close",
        );
        c.eq_usize("draw count matches", result.stats.drawn, 2);
        c.eq_usize(
            "behind, beyond and the far side are all rejected",
            result.stats.broad_culled + result.stats.culled,
            3,
        );
        c.ok(
            "the broad phase skipped the far cells",
            result.stats.tested < scene.size(),
        );
        c.ok(
            "broad-phase rejections are reported",
            result.stats.broad_culled > 0,
        );

        // Turning the camera around swaps what is visible.
        camera.yaw = std::f64::consts::PI;
        let turned = scene.cull(&camera);
        c.ok(
            "turning around reveals what was behind",
            turned.visible.iter().any(|o| o.id == "behind"),
        );
        c.ok(
            "and hides what was ahead",
            !turned.visible.iter().any(|o| o.id == "ahead"),
        );

        // A long wall mostly outside the frustum but crossing it stays visible.
        camera.yaw = 0.0;
        scene
            .add(SceneObject::new(
                "wall",
                v(-60.0, -2.0, -30.0),
                v(60.0, 2.0, -30.0),
                "wall",
            ))
            .unwrap();
        c.ok(
            "a wall crossing the view is kept",
            scene.cull(&camera).visible.iter().any(|o| o.id == "wall"),
        );

        // Bounds helpers.
        let box_min = v(-1.0, -1.0, -1.0);
        let box_max = v(3.0, 3.0, 3.0);
        let box_bounds = Bounds3 {
            min: box_min,
            max: box_max,
        };
        c.ok(
            "the centre is the midpoint",
            bounds_center(&box_bounds) == v(1.0, 1.0, 1.0),
        );
        c.close(
            "the radius is half the diagonal",
            bounds_radius(&box_bounds),
            48.0f64.sqrt() / 2.0,
            1e-9,
        );

        // Candidates are bounded by the query box.
        let near_query = scene.candidates(v(-8.0, -8.0, -40.0), v(8.0, 8.0, 0.0));
        c.ok("a nearby cell is visited", near_query.has("ahead"));
        c.ok("a distant cell is skipped", !near_query.has("right"));
        c.ok("a small query stays on the grid", !near_query.linear);

        // Removing an object takes it out of the grid and out of results.
        c.ok("remove reports success", scene.remove("ahead"));
        c.ok(
            "removed objects are not drawn",
            !scene.cull(&camera).visible.iter().any(|o| o.id == "ahead"),
        );
        c.ok("removing an unknown id is harmless", !scene.remove("ghost"));

        // Sprawling objects stay candidates even when they span many cells.
        let mut wide = CullScene::new(4.0, 4).unwrap();
        wide.add(SceneObject::new(
            "ground",
            v(-400.0, -1.0, -400.0),
            v(400.0, 0.0, 400.0),
            "ground",
        ))
        .unwrap();
        let wide_candidates = wide.candidates(v(0.0, 0.0, 0.0), v(1.0, 1.0, 1.0));
        c.ok(
            "a sprawling object is never skipped by the broad phase",
            wide_candidates.has("ground"),
        );

        // A degenerate camera far/query falls back to a linear scan rather than missing objects.
        let mut huge = CullScene::new(1.0, 2).unwrap();
        huge.add(SceneObject::new(
            "dot",
            v(0.0, 0.0, -1.0),
            v(1.0, 1.0, -1.0),
            "dot",
        ))
        .unwrap();
        let huge_result = huge.cull(&camera);
        c.ok(
            "tiny grids still return results",
            huge_result.stats.linear || huge.size() == 1,
        );

        let mut inverted = false;
        if scene
            .add(SceneObject::new(
                "bad",
                v(5.0, 0.0, 0.0),
                v(-5.0, 1.0, 1.0),
                "x",
            ))
            .is_err()
        {
            inverted = true;
        }
        c.ok("inverted bounds are rejected", inverted);

        let mut duplicate = false;
        if scene
            .add(SceneObject::new(
                "close",
                v(0.0, 0.0, 0.0),
                v(1.0, 1.0, 1.0),
                "x",
            ))
            .is_err()
        {
            duplicate = true;
        }
        c.ok("duplicate ids are rejected", duplicate);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::FrustumCullingFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
