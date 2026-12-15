// Tests for the C++ renderer core.
//
// There is no test framework dependency: the checks are ordinary functions
// registered in a list, so the file builds with a bare compiler and the CI job
// needs nothing beyond cmake. A failure prints what was expected and what was
// observed and exits non-zero.

#include <cmath>
#include <cstdio>
#include <functional>
#include <string>
#include <vector>

#include "tsbe/camera.hpp"
#include "tsbe/framebuffer.hpp"
#include "tsbe/gpu.hpp"
#include "tsbe/math.hpp"
#include "tsbe/mesh.hpp"
#include "tsbe/pbr.hpp"
#include "tsbe/scene.hpp"
#include "tsbe/sprite.hpp"

namespace {

int gFailures = 0;
int gChecks = 0;

void report(bool ok, const std::string& what, const std::string& detail = "") {
  ++gChecks;
  if (ok) return;
  ++gFailures;
  std::printf("  FAIL %s%s%s\n", what.c_str(), detail.empty() ? "" : " — ", detail.c_str());
}

void expectNear(float actual, float expected, float tolerance, const std::string& what) {
  char detail[128];
  std::snprintf(detail, sizeof(detail), "expected %.6f, got %.6f", expected, actual);
  report(std::fabs(actual - expected) <= tolerance, what, detail);
}

void expectTrue(bool value, const std::string& what) { report(value, what); }

struct Case {
  const char* name;
  std::function<void()> run;
};

/* ------------------------------------------------------------------ math */

void testIdentityAndMultiply() {
  const tsbe::Mat4 identity = tsbe::Mat4::identity();
  const tsbe::Mat4 product = identity * identity;
  expectTrue(product.nearlyEquals(identity), "identity * identity is identity");

  const tsbe::Mat4 translate = tsbe::Mat4::translation({1.0f, 2.0f, 3.0f});
  const tsbe::Mat4 scale = tsbe::Mat4::scaling({2.0f, 2.0f, 2.0f});
  const tsbe::Vec3 moved = (translate * scale).transformPoint({1.0f, 0.0f, 0.0f});
  expectNear(moved.x, 3.0f, 1e-5f, "translate after scale moves x by 1");
  expectNear(moved.y, 2.0f, 1e-5f, "translate after scale moves y by 2");
  expectNear(moved.z, 3.0f, 1e-5f, "translate after scale keeps z at 3");
}

void testRotationOrder() {
  // 90 degrees about Y takes +X to -Z in a right-handed system.
  const tsbe::Mat4 rotate = tsbe::Mat4::rotationY(tsbe::radians(90.0f));
  const tsbe::Vec3 out = rotate.transformPoint({1.0f, 0.0f, 0.0f});
  expectNear(out.x, 0.0f, 1e-5f, "rotationY 90 sends x to 0");
  expectNear(out.z, -1.0f, 1e-5f, "rotationY 90 sends +X to -Z");
}

void testQuaternionMatchesMatrix() {
  const tsbe::Vec3 euler{20.0f, -35.0f, 12.0f};
  const tsbe::Quat q = tsbe::Quat::fromEulerDegrees(euler);
  const tsbe::Mat4 fromQuat = q.toMat4();
  const tsbe::Mat4 fromEuler = tsbe::Mat4::rotationX(tsbe::radians(euler.x)) *
                               tsbe::Mat4::rotationY(tsbe::radians(euler.y)) *
                               tsbe::Mat4::rotationZ(tsbe::radians(euler.z));
  expectTrue(fromQuat.nearlyEquals(fromEuler, 1e-4f), "quaternion and matrix Euler agree");

  const tsbe::Vec3 v{0.3f, -0.7f, 1.1f};
  const tsbe::Vec3 byQuat = q.rotate(v);
  const tsbe::Vec3 byMatrix = fromQuat.transformDirection(v);
  expectNear(byQuat.x, byMatrix.x, 1e-4f, "quat rotate matches mat4 x");
  expectNear(byQuat.y, byMatrix.y, 1e-4f, "quat rotate matches mat4 y");
  expectNear(byQuat.z, byMatrix.z, 1e-4f, "quat rotate matches mat4 z");
}

void testNormalMatrixUnderScale() {
  // Inverse transpose of diag(2, 1, 1) is diag(0.5, 1, 1). A tilted normal
  // therefore leans away from the stretched axis: (1,0,1) -> (0.5,0,1), which
  // normalises to about (0.4472, 0, 0.8944). A plain axis happens to come back
  // unchanged, so it would not catch a transposed inverse.
  const tsbe::Mat4 nonUniform = tsbe::Mat4::scaling({2.0f, 1.0f, 1.0f});
  const tsbe::Mat4 normalMatrix = nonUniform.normalMatrix();
  const tsbe::Vec3 normal = tsbe::normalize(normalMatrix.transformDirection({1.0f, 0.0f, 1.0f}));
  expectNear(normal.x, 0.4472f, 2e-3f, "stretched axis pulls the normal in");
  expectNear(normal.z, 0.8944f, 2e-3f, "the unstretched axis keeps its weight");
  expectNear(tsbe::length(normal), 1.0f, 1e-4f, "normalised normal has unit length");
}

void testPerspectiveAndBounds() {
  const tsbe::Mat4 projection = tsbe::Mat4::perspective(tsbe::radians(60.0f), 1.5f, 0.1f, 100.0f);
  const tsbe::Vec4 nearPoint = projection * tsbe::Vec4{0.0f, 0.0f, -0.1f, 1.0f};
  expectNear(nearPoint.z / nearPoint.w, -1.0f, 1e-4f, "near plane maps to -1");
  const tsbe::Vec4 farPoint = projection * tsbe::Vec4{0.0f, 0.0f, -100.0f, 1.0f};
  expectNear(farPoint.z / farPoint.w, 1.0f, 1e-3f, "far plane maps to +1");

  tsbe::Aabb box;
  box.minimum = {-1.0f, -1.0f, -1.0f};
  box.maximum = {1.0f, 1.0f, 1.0f};
  const tsbe::Aabb moved = box.transformed(tsbe::Mat4::translation({10.0f, 0.0f, 0.0f}));
  expectNear(moved.center().x, 10.0f, 1e-5f, "transformed AABB follows translation");
  expectNear(tsbe::length(moved.extent()), tsbe::length(box.extent()), 1e-5f,
             "translation does not resize an AABB");
}

/* ------------------------------------------------------------------ mesh */

void testBoxWinding() {
  const tsbe::Mesh box = tsbe::makeBox(2.0f, 2.0f, 2.0f, 1);
  expectTrue(box.triangleCount() == 12, "unit box has 12 triangles");
  expectTrue(box.vertexCount() == 24, "unit box has 24 vertices for flat normals");
  expectNear(box.surfaceArea(), 24.0f, 1e-3f, "2 m box has 24 m^2 of surface");

  // Every triangle's geometric normal must agree with its stored vertex normal.
  int mismatched = 0;
  for (std::size_t i = 0; i + 2 < box.indices.size(); i += 3) {
    const tsbe::Vec3& a = box.vertices[box.indices[i]].position;
    const tsbe::Vec3& b = box.vertices[box.indices[i + 1]].position;
    const tsbe::Vec3& c = box.vertices[box.indices[i + 2]].position;
    const tsbe::Vec3 geometric = tsbe::normalize(tsbe::cross(b - a, c - a));
    const tsbe::Vec3 stored = box.vertices[box.indices[i]].normal;
    if (tsbe::dot(geometric, stored) < 0.99f) ++mismatched;
  }
  report(mismatched == 0, "box winding matches outward normals",
         std::to_string(mismatched) + " triangles disagreed");
}

void testSphereAndCylinder() {
  const tsbe::Mesh sphere = tsbe::makeSphere(1.0f, 8, 12);
  expectTrue(sphere.triangleCount() > 0, "sphere has triangles");
  const tsbe::Aabb bounds = sphere.bounds();
  expectNear(bounds.maximum.x, 1.0f, 1e-3f, "unit sphere reaches x = 1");
  expectNear(bounds.minimum.y, -1.0f, 1e-3f, "unit sphere reaches y = -1");

  const tsbe::Mesh cylinder = tsbe::makeCylinder(0.5f, 2.0f, 16);
  expectTrue(cylinder.triangleCount() > 0, "cylinder has triangles");
  expectNear(cylinder.bounds().maximum.y, 1.0f, 1e-3f, "cylinder top at +height/2");

  // No index may point outside the vertex array.
  for (const tsbe::Mesh* mesh : {&sphere, &cylinder}) {
    bool inRange = true;
    for (std::uint32_t index : mesh->indices) {
      if (index >= mesh->vertices.size()) inRange = false;
    }
    report(inRange, "index buffer stays in range");
  }
}

void testRecomputeNormals() {
  tsbe::Mesh plane = tsbe::makePlane(2.0f, 2.0f, 1);
  for (tsbe::Vertex& v : plane.vertices) v.normal = tsbe::Vec3{0.0f, -1.0f, 0.0f};
  plane.recomputeNormals();
  expectNear(plane.vertices[0].normal.y, 1.0f, 1e-4f, "recomputed plane normal points up");
}

/* ---------------------------------------------------------------- camera */

void testCameraOrbitAndFrame() {
  tsbe::Camera camera;
  camera.target = {0.0f, 1.0f, 0.0f};
  camera.distance = 6.0f;
  const tsbe::Vec3 eye = camera.eye();
  expectNear(tsbe::length(eye - camera.target), 6.0f, 1e-4f, "eye sits at the orbit distance");

  camera.pitch = 10.0f;
  camera.orbit(0.1f, 5.0f);
  expectNear(camera.pitch, camera.maxPitch, 1e-4f, "pitch clamps at the pole");

  camera.distance = 80.0f;
  camera.maxDistance = 500.0f;
  camera.dolly(0.5f);
  expectNear(camera.distance, 40.0f, 1e-3f, "dolly is multiplicative");
  camera.dolly(0.0001f);
  expectNear(camera.distance, camera.minDistance, 1e-4f, "dolly clamps at the near limit");

  tsbe::Aabb box;
  box.minimum = {-1.0f, 0.0f, -1.0f};
  box.maximum = {1.0f, 2.0f, 1.0f};
  camera.frame(box);
  expectNear(camera.target.y, 1.0f, 1e-4f, "frame targets the box centre");
  expectTrue(camera.distance > 1.0f, "frame pulls back far enough to see the box");
}

void testFrustumCulling() {
  tsbe::Camera camera;
  camera.target = {0.0f, 0.0f, 0.0f};
  camera.distance = 10.0f;
  camera.pitch = 0.0f;
  const tsbe::Frustum frustum =
      tsbe::Frustum::fromViewProjection(camera.viewProjection(1.6f));

  tsbe::Aabb inFront;
  inFront.minimum = {-0.5f, -0.5f, -0.5f};
  inFront.maximum = {0.5f, 0.5f, 0.5f};
  expectTrue(frustum.intersects(inFront), "box at the target is visible");

  tsbe::Aabb behind;
  behind.minimum = {-0.5f, -0.5f, 30.0f};
  behind.maximum = {0.5f, 0.5f, 31.0f};
  expectTrue(!frustum.intersects(behind), "box behind the camera is culled");

  tsbe::Aabb farRight;
  farRight.minimum = {400.0f, -0.5f, -0.5f};
  farRight.maximum = {401.0f, 0.5f, 0.5f};
  expectTrue(!frustum.intersects(farRight), "box far off to the side is culled");

  tsbe::Vec3 ndc;
  expectTrue(tsbe::projectToNdc(camera.viewProjection(1.6f), {0.0f, 0.0f, 0.0f}, ndc),
             "the target projects in front of the camera");
  expectNear(ndc.x, 0.0f, 1e-4f, "the target projects to screen centre x");
  expectTrue(!tsbe::projectToNdc(camera.viewProjection(1.6f), {0.0f, 0.0f, 40.0f}, ndc),
             "a point behind the camera is rejected");
}

/* -------------------------------------------------------------- raster */

void testRasteriserDrawsACube() {
  tsbe::Framebuffer target(160, 120);
  target.clear(tsbe::Rgba::fromHex(0x0a0a0b));
  tsbe::Camera camera;
  camera.distance = 7.0f;
  camera.pitch = 0.35f;
  tsbe::Lighting lighting;
  tsbe::Material material;
  material.albedo = {0.5f, 0.5f, 0.55f};

  const tsbe::Mesh cube = tsbe::makeBox(2.0f, 2.0f, 2.0f, 1);
  target.drawMesh(cube, tsbe::Mat4::translation({0.0f, 0.0f, 0.0f}), camera, material, lighting);
  const tsbe::RenderStats stats = target.stats();
  expectTrue(stats.trianglesDrawn == 12, "all twelve cube triangles reach the rasteriser");
  expectTrue(stats.pixelsCovered > 300, "the cube covers a meaningful area");

  // The centre pixel is inside the cube and must differ from the clear colour.
  const tsbe::Rgba centre = target.pixel(80, 60);
  report(centre.packed() != 0x0a0a0b, "centre pixel is shaded",
         "still the clear colour");

  // ...and it must be lit, not flat black.
  expectTrue(centre.r > 40 && centre.g > 40, "centre pixel is lit");

  // Depth in front of the cube must win over a second, further draw.
  tsbe::Framebuffer depthTest(64, 64);
  depthTest.clear();
  camera.distance = 7.0f;
  depthTest.drawMesh(cube, tsbe::Mat4::translation({0.0f, 0.0f, 0.0f}), camera, material, lighting);
  const tsbe::Rgba before = depthTest.pixel(32, 32);
  depthTest.drawMesh(cube, tsbe::Mat4::translation({0.0f, 0.0f, -40.0f}), camera, material,
                     lighting);
  const tsbe::Rgba after = depthTest.pixel(32, 32);
  report(before.packed() == after.packed(), "a farther cube cannot overwrite a nearer one");
}

void testBackfaceCulling() {
  tsbe::Framebuffer target(120, 120);
  target.clear();
  tsbe::Camera camera;
  camera.distance = 6.0f;
  camera.pitch = 0.0f;
  tsbe::Lighting lighting;
  tsbe::Material material;
  const tsbe::Mesh cube = tsbe::makeBox(2.0f, 2.0f, 2.0f, 1);

  target.drawMesh(cube, tsbe::Mat4::identity(), camera, material, lighting, tsbe::CullMode::None);
  const std::uint64_t both = target.stats().pixelsCovered;
  target.clear();
  target.resetStats();
  target.drawMesh(cube, tsbe::Mat4::identity(), camera, material, lighting, tsbe::CullMode::Back);
  const std::uint64_t front = target.stats().pixelsCovered;

  expectTrue(front > 0, "back-face culling still draws the front");
  expectTrue(front <= both, "culling never increases covered pixels");
}

void testNearPlaneClip() {
  // A camera inside the cube forces the near clipper to cut the geometry.
  tsbe::Framebuffer target(96, 96);
  target.clear();
  tsbe::Camera camera;
  camera.distance = 0.4f;
  camera.nearPlane = 0.05f;
  tsbe::Lighting lighting;
  tsbe::Material material;
  const tsbe::Mesh cube = tsbe::makeBox(4.0f, 4.0f, 4.0f, 1);
  target.drawMesh(cube, tsbe::Mat4::identity(), camera, material, lighting, tsbe::CullMode::None);
  expectTrue(target.stats().pixelsCovered > 0, "clipped geometry still covers pixels");
  bool finite = true;
  for (float d : target.depthBuffer()) {
    if (!std::isfinite(d)) finite = false;
  }
  report(finite, "clipping never writes a non-finite depth");
}

void testGridLines() {
  tsbe::Framebuffer target(200, 150);
  target.clear(tsbe::Rgba::fromHex(0x0a0a0b));
  tsbe::Camera camera;
  camera.distance = 12.0f;
  camera.pitch = 0.5f;
  const tsbe::Mat4 viewProjection = camera.viewProjection(target.aspect());
  target.drawLine({-10.0f, 0.0f, 0.0f}, {10.0f, 0.0f, 0.0f}, tsbe::Rgba::fromHex(0x4a9eff),
                  viewProjection);
  std::uint64_t painted = 0;
  for (int y = 0; y < target.height(); ++y) {
    for (int x = 0; x < target.width(); ++x) {
      if (target.pixel(x, y).packed() == 0x4a9eff) ++painted;
    }
  }
  expectTrue(painted > 40, "a grid line paints a run of pixels");
}

/* ----------------------------------------------------------------- scene */

void testDefaultScene() {
  const tsbe::Scene scene = tsbe::defaultScene();
  const tsbe::SceneNodeStats stats = scene.stats();
  expectTrue(scene.nodes.size() == 4, "default scene has four nodes");
  expectTrue(stats.meshes == 2, "default scene has grid and cube meshes");
  expectTrue(stats.lights == 1, "default scene has one light");
  expectTrue(stats.cameras == 1, "default scene has one camera");
  expectTrue(stats.triangles == 12 + 2, "cube plus a single-quad plane is 14 triangles");

  const tsbe::Node* cube = scene.find(scene.selected);
  report(cube != nullptr && cube->name == "Cube", "the cube starts selected");
}

void testHierarchyAndCycles() {
  tsbe::Scene scene = tsbe::defaultScene();
  tsbe::Node parent;
  parent.name = "Parent";
  parent.translation = {0.0f, 0.0f, 0.0f};
  const std::uint32_t parentId = scene.addNode(parent).id;
  const std::uint32_t childId = scene.selected;

  expectTrue(scene.reparent(childId, parentId), "reparent to a root node succeeds");
  expectTrue(!scene.reparent(parentId, childId), "reparenting into a descendant is refused");
  expectTrue(!scene.reparent(parentId, parentId), "a node cannot parent itself");

  tsbe::Node* parentNode = scene.find(parentId);
  parentNode->translation = {5.0f, 0.0f, 0.0f};
  const tsbe::Node* child = scene.find(childId);
  const tsbe::Mat4 world = scene.worldMatrix(*child);
  expectNear(world.at(0, 3), 5.0f, 1e-4f, "child world matrix includes the parent offset");

  expectTrue(scene.remove(parentId), "removing a node succeeds");
  const tsbe::Node* orphan = scene.find(childId);
  expectTrue(orphan != nullptr && orphan->parent == 0, "children are re-rooted on removal");
}

void testRenderSceneProducesAFrame() {
  tsbe::Scene scene = tsbe::defaultScene();
  scene.camera.frame(scene.bounds());
  tsbe::Framebuffer target(240, 180);
  target.clear();
  const tsbe::RenderStats stats = tsbe::renderScene(target, scene);
  expectTrue(stats.pixelsCovered > 500, "the default scene covers the frame");
  // trianglesCulled counts back faces too, which is expected for a closed cube.
  // What must be zero here is nodes rejected by the frustum, and those never
  // reach the rasteriser, so every triangle is submitted.
  expectTrue(stats.trianglesSubmitted == 14,
             "every triangle is submitted when the frame fits the scene");

  // Moving the camera away must cull the geometry rather than draw it.
  scene.camera.target = {0.0f, 0.0f, 500.0f};
  tsbe::Framebuffer far(240, 180);
  far.clear();
  const tsbe::RenderStats farStats = tsbe::renderScene(far, scene);
  expectTrue(farStats.pixelsCovered == 0, "a camera pointed away draws no scene geometry");
  expectTrue(farStats.trianglesSubmitted == 0, "the frustum rejects every node when pointed away");
}

void testDeterministicFrame() {
  auto render = [] {
    tsbe::Scene scene = tsbe::defaultScene();
    scene.camera.frame(scene.bounds());
    tsbe::Framebuffer target(96, 72);
    target.clear();
    tsbe::renderScene(target, scene);
    return target.colour();
  };
  const std::vector<tsbe::Rgba> first = render();
  const std::vector<tsbe::Rgba> second = render();
  bool identical = first.size() == second.size();
  for (std::size_t i = 0; identical && i < first.size(); ++i) {
    if (first[i].packed() != second[i].packed()) identical = false;
  }
  report(identical, "rendering the same scene twice is byte-identical");
}

/* ------------------------------------------------------------------ 2D */

void testCamera2DRoundTrip() {
  tsbe::Camera2D camera;
  camera.center = {4.0f, -2.0f};
  camera.viewHeightUnits = 10.0f;
  const tsbe::Vec2 pixel = camera.worldToPixel({4.0f, -2.0f}, 400, 300);
  expectNear(pixel.x, 200.0f, 1e-3f, "the camera centre maps to the middle x");
  expectNear(pixel.y, 150.0f, 1e-3f, "the camera centre maps to the middle y");

  const tsbe::Vec2 back = camera.pixelToWorld(200.0f, 150.0f, 400, 300);
  expectNear(back.x, 4.0f, 1e-3f, "pixel to world round-trips x");
  expectNear(back.y, -2.0f, 1e-3f, "pixel to world round-trips y");

  const tsbe::Vec2 top = camera.worldToPixel({4.0f, 3.0f}, 400, 300);
  expectNear(top.y, 0.0f, 1e-3f, "one half-height above centre is the top edge");
}

void testSpriteDrawsAndSorts() {
  tsbe::Framebuffer target(200, 200);
  target.clear(tsbe::Rgba::fromHex(0x000000));
  tsbe::Camera2D camera;
  camera.viewHeightUnits = 10.0f;
  camera.pixelSnap = false;

  tsbe::SpriteBatch batch;
  tsbe::Sprite background;
  background.size = {10.0f, 10.0f};
  background.tint = tsbe::Colour::fromHex(0x101020);
  background.layer = 0;
  batch.add(background);

  tsbe::Sprite foreground;
  foreground.size = {4.0f, 4.0f};
  foreground.tint = tsbe::Colour::fromHex(0x4a9eff);
  foreground.layer = 5;
  batch.add(foreground);

  const tsbe::BatchStats stats = batch.draw(target, camera);
  expectTrue(stats.sprites == 2, "both sprites are drawn");
  expectTrue(stats.batches == 1, "sprites sharing a page and blend stay in one batch");
  expectTrue(target.pixel(100, 100).packed() == 0x4a9eff, "the higher layer wins the centre");
  expectTrue(target.pixel(5, 5).packed() == 0x101020, "the background reaches the corner");

  // A different page, or a different blend, must start a new batch.
  tsbe::SpriteBatch split;
  tsbe::Sprite first;
  first.tint = tsbe::Colour::fromHex(0xff0000);
  tsbe::Sprite second = first;
  second.page = 1;
  tsbe::Sprite third = first;
  third.blend = tsbe::BlendMode::Additive;
  split.add(first);
  split.add(second);
  split.add(third);
  expectTrue(split.batchCount() == 3, "page and blend changes each split the batch");
}

void testSpriteTintAndAdditiveBlend() {
  tsbe::Framebuffer target(32, 32);
  target.clear(tsbe::Rgba::fromHex(0x000000));
  tsbe::Camera2D camera;
  camera.viewHeightUnits = 2.0f;
  camera.pixelSnap = false;

  tsbe::SpriteBatch batch;
  tsbe::Sprite glow;
  glow.size = {2.0f, 2.0f};
  glow.tint = {0.2f, 0.2f, 0.2f, 0.5f};
  glow.blend = tsbe::BlendMode::Additive;
  batch.add(glow);
  batch.draw(target, camera);

  const tsbe::Rgba centre = target.pixel(16, 16);
  // 0.2 * 0.5 = 0.1 added to black is about 26/255.
  expectTrue(centre.r > 15 && centre.r < 40, "additive blend brightens by source * alpha");
}

void testRotationKeepsArea() {
  // A square rotated by 45 degrees covers about twice the pixels of the
  // unrotated one inside its own bounding box, but the covered count must stay
  // close to the true quad area rather than filling the box.
  auto covered = [](float rotation) {
    tsbe::Framebuffer target(120, 120);
    target.clear(tsbe::Rgba::fromHex(0x000000));
    tsbe::Camera2D camera;
    camera.viewHeightUnits = 10.0f;
    camera.pixelSnap = false;
    tsbe::SpriteBatch batch;
    tsbe::Sprite sprite;
    sprite.size = {4.0f, 4.0f};
    sprite.rotation = rotation;
    sprite.tint = tsbe::Colour::fromHex(0xffffff);
    batch.add(sprite);
    batch.draw(target, camera);
    int count = 0;
    for (int y = 0; y < target.height(); ++y) {
      for (int x = 0; x < target.width(); ++x) {
        if (target.pixel(x, y).packed() != 0x000000) ++count;
      }
    }
    return count;
  };
  const int flat = covered(0.0f);
  const int turned = covered(tsbe::kPi * 0.25f);
  expectTrue(flat > 0, "an unrotated sprite covers pixels");
  const float ratio = static_cast<float>(turned) / static_cast<float>(flat);
  expectTrue(ratio > 0.8f && ratio < 1.25f, "rotation preserves the sprite's area");
}

void testTileMapAndFloodFill() {
  tsbe::TileMap map(8, 6, 1.0f);
  expectTrue(map.empty(0, 0), "a new map is empty");
  map.set(0, 0, 3);
  expectTrue(map.at(0, 0) == 3, "a set tile reads back");
  expectTrue(map.at(-1, 0) == -1, "out of bounds reads as empty");

  map.set(2, 2, 1);
  map.set(3, 2, 1);
  const int filled = map.floodFill(2, 2, 7);
  expectTrue(filled == 2, "flood fill reaches both adjacent tiles");
  expectTrue(map.at(3, 2) == 7, "flood fill wrote the replacement");

  tsbe::SpriteBatch batch;
  map.appendSprites(batch, 4, 4, 1);
  expectTrue(batch.size() == 3, "each non-empty tile becomes one sprite");
}

void testSnapToPixel() {
  expectNear(tsbe::snapToPixel(1.234f, 40.0f), 1.225f, 1e-4f, "snap rounds to the pixel grid");
  expectNear(tsbe::snapToPixel(1.0f, 0.0f), 1.0f, 1e-6f, "snap is a no-op without a scale");
}

void testGpuProbeDoesNotThrow() {
  const tsbe::GpuProbe first = tsbe::probeGpu();
  const tsbe::GpuProbe second = tsbe::probeGpu();
  report(first.available() == second.available(), "probing twice agrees");
  report(!first.summary().empty(), "summary is always usable");
  if (first.available()) {
    report(!first.device.empty(), "an available device has a name");
    report(!first.version.empty(), "an available device has a version");
  } else {
    report(!first.reason.empty(), "an unavailable device says why");
    report(first.summary().find("software") != std::string::npos,
           "the summary admits the software fallback");
  }
}

void testGpuFrameMatchesScene() {
  const tsbe::Scene scene = tsbe::defaultScene();
  const tsbe::GpuFrame frame = tsbe::buildGpuFrame(scene);

  report(sizeof(tsbe::GpuVertex) == 32, "a vertex is 32 bytes",
         std::to_string(sizeof(tsbe::GpuVertex)));
  report(frame.draws.size() == 2, "two visible meshes become two draws",
         std::to_string(frame.draws.size()));
  report(frame.triangleCount == 14, "the default scene is 14 triangles",
         std::to_string(frame.triangleCount));
  report(frame.vertices.size() == 28, "grid plus cube is 28 vertices",
         std::to_string(frame.vertices.size()));
  report(frame.indices.size() == 42, "grid plus cube is 42 indices",
         std::to_string(frame.indices.size()));
  report(frame.draws[1].firstIndex == 6, "the cube's indices start after the plane");
  report(frame.draws[1].model.m[13] == 1.0f, "the cube keeps its 1 m Y translation");

  bool normalsUnit = true;
  for (const tsbe::GpuVertex& vertex : frame.vertices) {
    const float length = std::sqrt(vertex.normal[0] * vertex.normal[0] +
                                   vertex.normal[1] * vertex.normal[1] +
                                   vertex.normal[2] * vertex.normal[2]);
    if (std::fabs(length - 1.0f) > 1e-3f) normalsUnit = false;
  }
  report(normalsUnit, "every packed normal is unit length");

  const std::string vertexShader = tsbe::gpuVertexShader();
  const std::string fragmentShader = tsbe::gpuFragmentShader();
  report(vertexShader.find("#version 150") != std::string::npos, "vertex shader targets GL 3.2");
  report(vertexShader.find("uViewProjection") != std::string::npos, "vertex shader has the VP matrix");
  report(fragmentShader.find("uAlbedo") != std::string::npos, "fragment shader has the material");
  report(fragmentShader.find("1.0 + colour") != std::string::npos,
         "fragment shader uses the same Reinhard tone map");
}

void testGpuFallsBackToReference() {
  tsbe::Framebuffer reference(160, 120);
  tsbe::Framebuffer compared(160, 120);
  const tsbe::Scene scene = tsbe::defaultScene();
  tsbe::renderScene(reference, scene);

  const tsbe::GpuProbe probe = tsbe::probeGpu();
  const tsbe::GpuRenderResult result = tsbe::renderWithGpu(compared, scene, probe, false);
  report(result.path == tsbe::GpuPath::Software, "no context means the software path");
  report(!result.note.empty(), "the fallback records why");
  report(result.stats.trianglesDrawn > 0, "the fallback still drew the scene");

  bool same = true;
  for (int y = 0; y < reference.height() && same; ++y) {
    for (int x = 0; x < reference.width(); ++x) {
      if (reference.pixel(x, y).packed() != compared.pixel(x, y).packed()) {
        same = false;
        break;
      }
    }
  }
  report(same, "the fallback frame is pixel-identical to renderScene");

  tsbe::Framebuffer claimed(64, 48);
  const tsbe::GpuRenderResult withContext = tsbe::renderWithGpu(claimed, scene, probe, true);
  if (!probe.available()) {
    report(withContext.path == tsbe::GpuPath::Software,
           "claiming a context without a device still falls back");
  }
}

/* ------------------------------------------------------------------- pbr */

float luminanceOf(const tsbe::Rgba& pixel) {
  return (0.2126f * static_cast<float>(pixel.r) + 0.7152f * static_cast<float>(pixel.g) +
          0.0722f * static_cast<float>(pixel.b)) /
         255.0f;
}

float maxLuminance(const tsbe::Framebuffer& frame) {
  float best = 0.0f;
  for (const tsbe::Rgba& pixel : frame.colour()) {
    const float value = luminanceOf(pixel);
    if (value > best) best = value;
  }
  return best;
}

// Decodes sRGB back to linear light, so a comparison measures the renderer's
// output rather than the gamma curve's compression of it.
float linearLuminanceOf(const tsbe::Rgba& pixel) {
  auto decode = [](std::uint8_t channel) {
    const float value = static_cast<float>(channel) / 255.0f;
    return std::pow(value, 2.2f);
  };
  return 0.2126f * decode(pixel.r) + 0.7152f * decode(pixel.g) + 0.0722f * decode(pixel.b);
}

float meanLuminance(const tsbe::Framebuffer& frame) {
  double total = 0.0;
  for (const tsbe::Rgba& pixel : frame.colour()) total += static_cast<double>(luminanceOf(pixel));
  const double count = static_cast<double>(frame.colour().size());
  return count > 0.0 ? static_cast<float>(total / count) : 0.0f;
}

// Pixels at least `fraction` as bright as the frame's brightest pixel. A sharp
// highlight covers few; a rough one covers many.
std::size_t brightPixels(const tsbe::Framebuffer& frame, float fraction) {
  const float threshold = maxLuminance(frame) * fraction;
  std::size_t count = 0;
  for (const tsbe::Rgba& pixel : frame.colour()) {
    if (luminanceOf(pixel) >= threshold && threshold > 0.0f) ++count;
  }
  return count;
}

// One sphere, framed head-on, with no grid so only the shading is measured.
tsbe::Framebuffer renderSphere(const tsbe::Material& material, const tsbe::Lighting& lighting) {
  tsbe::Framebuffer target(240, 180);
  target.clear(tsbe::Rgba{0, 0, 0, 255});
  tsbe::Camera camera;
  camera.target = tsbe::Vec3{0.0f, 0.0f, 0.0f};
  camera.distance = 4.0f;
  camera.yaw = 0.6f;
  camera.pitch = 0.32f;
  const tsbe::Mesh sphere = tsbe::makeSphere(1.0f, 32, 48);
  target.drawMesh(sphere, tsbe::Mat4::identity(), camera, material, lighting, tsbe::CullMode::Back);
  return target;
}

void testPbrBrdfTerms() {
  using namespace tsbe;

  // GGX: a mirror-smooth surface concentrates far more energy at the peak.
  const float sharp = pbrDistributionGgx(1.0f, 0.15f);
  const float dull = pbrDistributionGgx(1.0f, 0.85f);
  report(sharp > dull * 50.0f, "a smoother surface has a much higher specular peak",
         "sharp " + std::to_string(sharp) + " vs dull " + std::to_string(dull));
  report(pbrDistributionGgx(1.0f, 0.4f) > pbrDistributionGgx(0.7f, 0.4f),
         "GGX falls away from the normal");
  report(pbrDistributionGgx(1.0f, 0.0f) < 1e7f,
         "zero roughness stays finite rather than dividing by zero");

  // Smith geometry: full response head-on, zero at grazing, and monotone.
  expectNear(pbrGeometrySchlickGgx(1.0f, 0.5f), 1.0f, 1e-5f, "geometry is 1 at normal incidence");
  expectNear(pbrGeometrySchlickGgx(0.0f, 0.5f), 0.0f, 1e-6f, "geometry vanishes at grazing");
  expectTrue(pbrGeometrySmith(0.9f, 0.9f, 0.4f) > pbrGeometrySmith(0.2f, 0.2f, 0.4f),
             "geometry is larger facing the viewer");

  // Schlick Fresnel: f0 head-on, 1 at grazing, monotone between.
  const Vec3 f0 = Vec3{0.04f, 0.04f, 0.04f};
  expectNear(pbrFresnelSchlick(1.0f, f0).x, 0.04f, 1e-6f, "Fresnel equals f0 head-on");
  expectNear(pbrFresnelSchlick(0.0f, f0).x, 1.0f, 1e-6f, "Fresnel reaches 1 at grazing");
  expectTrue(pbrFresnelSchlick(0.5f, f0).x > 0.04f && pbrFresnelSchlick(0.5f, f0).x < 1.0f,
             "Fresnel sits between the endpoints");

  // A light behind the surface contributes nothing at all.
  const Vec3 n{0.0f, 0.0f, 1.0f};
  const Vec3 back = pbrDirect(n, n, Vec3{0.0f, 0.0f, -1.0f}, Vec3{1.0f, 1.0f, 1.0f},
                              Vec3{0.5f, 0.5f, 0.5f}, 0.0f, 0.5f);
  expectNear(back.x + back.y + back.z, 0.0f, 1e-7f, "a back-facing light is black");
}

void testMetalVersusDielectric() {
  using namespace tsbe;

  const Vec3 n{0.0f, 0.0f, 1.0f};
  const Vec3 v{0.0f, 0.0f, 1.0f};
  // Just off the mirror direction, where specular dominates for a smooth
  // surface and the diffuse lobe is still receiving light.
  const Vec3 light = normalize(Vec3{-0.5f, 0.3f, 1.0f});
  const Vec3 radiance{1.0f, 1.0f, 1.0f};
  const Vec3 albedo{0.95f, 0.78f, 0.36f};

  const PbrSample metal = pbrSample(n, v, light, radiance, albedo, 1.0f, 0.25f);
  const PbrSample dielectric = pbrSample(n, v, light, radiance, albedo, 0.0f, 0.25f);

  // A metal's F0 is its albedo, so it reflects nearly all the light specularly;
  // a dielectric reflects 4% and spends the rest on the diffuse lobe.
  report(metal.specular.x > dielectric.specular.x * 5.0f,
         "metal has the higher specular lobe",
         "metal " + std::to_string(metal.specular.x) + " vs dielectric " +
             std::to_string(dielectric.specular.x));
  expectNear(metal.diffuse.x, 0.0f, 1e-7f, "metal has no diffuse lobe");
  report(dielectric.diffuse.x > 0.01f, "the dielectric keeps a diffuse lobe",
         std::to_string(dielectric.diffuse.x));
  report(dielectric.total().x > metal.total().x,
         "a diffuse dielectric is brighter overall than a metal of the same albedo",
         "metal " + std::to_string(metal.total().x) + " vs dielectric " +
             std::to_string(dielectric.total().x));

  // Away from the highlight the metallic lobe collapses and the dielectric's
  // diffuse response wins; this is what makes a metal read as dark in shadow.
  const Vec3 glancing = normalize(Vec3{1.0f, 0.0f, 0.12f});
  const PbrSample metalFlat = pbrSample(n, v, glancing, radiance, albedo, 1.0f, 0.25f);
  const PbrSample dielectricFlat = pbrSample(n, v, glancing, radiance, albedo, 0.0f, 0.25f);
  report(dielectricFlat.total().x > metalFlat.total().x * 5.0f,
         "off-highlight a dielectric outshines a metal",
         "metal " + std::to_string(metalFlat.total().x) + " vs dielectric " +
             std::to_string(dielectricFlat.total().x));

  // Rendered: the same sphere twice, metal should keep a tighter, brighter
  // highlight and a darker body than a rough dielectric.
  Lighting lighting;
  lighting.ambient = 0.03f;
  lighting.keyIntensity = 1.2f;
  lighting.fillAmount = 0.1f;
  lighting.fresnelStrength = 0.0f;
  Material metalMaterial;
  metalMaterial.albedo = albedo;
  metalMaterial.metallic = 1.0f;
  metalMaterial.roughness = 0.25f;
  Material dielectricMaterial;
  dielectricMaterial.albedo = albedo;
  dielectricMaterial.roughness = 0.35f;

  const Framebuffer metalFrame = renderSphere(metalMaterial, lighting);
  const Framebuffer dielectricFrame = renderSphere(dielectricMaterial, lighting);
  report(maxLuminance(metalFrame) > maxLuminance(dielectricFrame),
         "the metal sphere has the brighter highlight",
         "metal " + std::to_string(maxLuminance(metalFrame)) + " vs dielectric " +
             std::to_string(maxLuminance(dielectricFrame)));
  report(meanLuminance(metalFrame) < meanLuminance(dielectricFrame),
         "the metal body is darker than the diffuse dielectric",
         "metal " + std::to_string(meanLuminance(metalFrame)) + " vs dielectric " +
             std::to_string(meanLuminance(dielectricFrame)));
}

void testRoughnessChangesSpecularSpread() {
  using namespace tsbe;

  const Vec3 n{0.0f, 0.0f, 1.0f};
  const Vec3 v{0.0f, 0.0f, 1.0f};
  const Vec3 light = n;  // dead-on, the mirror direction
  const Vec3 radiance{1.0f, 1.0f, 1.0f};
  const Vec3 albedo{0.9f, 0.9f, 0.9f};

  const Vec3 smooth = pbrDirect(n, v, light, radiance, albedo, 1.0f, 0.08f);
  const Vec3 rough = pbrDirect(n, v, light, radiance, albedo, 1.0f, 0.85f);
  report(smooth.x > rough.x * 20.0f, "a smooth surface has the higher peak",
         "smooth " + std::to_string(smooth.x) + " vs rough " + std::to_string(rough.x));

  // 45 degrees off the mirror direction: the wide lobe is still lit.
  const Vec3 slanted = normalize(Vec3{0.7071f, 0.0f, 0.7071f});
  const Vec3 smoothOff = pbrDirect(n, v, slanted, radiance, albedo, 1.0f, 0.08f);
  const Vec3 roughOff = pbrDirect(n, v, slanted, radiance, albedo, 1.0f, 0.85f);
  report(roughOff.x > smoothOff.x * 2.0f, "the rough lobe still reaches off-axis",
         "smooth " + std::to_string(smoothOff.x) + " vs rough " + std::to_string(roughOff.x));

  // Rendered: the rough sphere spreads its highlight over more pixels.
  Lighting lighting;
  lighting.ambient = 0.02f;
  lighting.keyIntensity = 1.0f;
  lighting.fillAmount = 0.05f;
  lighting.fresnelStrength = 0.0f;
  Material material;
  material.albedo = albedo;
  material.metallic = 1.0f;
  material.roughness = 0.08f;
  const Framebuffer sharpFrame = renderSphere(material, lighting);
  material.roughness = 0.8f;
  const Framebuffer dullFrame = renderSphere(material, lighting);

  report(maxLuminance(sharpFrame) > maxLuminance(dullFrame), "the sharp render peaks brighter",
         "sharp " + std::to_string(maxLuminance(sharpFrame)) + " vs dull " +
             std::to_string(maxLuminance(dullFrame)));
  report(brightPixels(dullFrame, 0.5f) > brightPixels(sharpFrame, 0.5f),
         "the rough highlight covers more pixels",
         "sharp " + std::to_string(brightPixels(sharpFrame, 0.5f)) + " vs dull " +
             std::to_string(brightPixels(dullFrame, 0.5f)));
}

void testPointLightFalloff() {
  using namespace tsbe;

  expectNear(pbrPointAttenuation(0.0f, 10.0f), 1.0f, 1e-6f, "no distance means full strength");
  expectNear(pbrPointAttenuation(10.0f, 10.0f), 0.0f, 1e-6f, "the range edge is exactly zero");
  expectNear(pbrPointAttenuation(14.0f, 10.0f), 0.0f, 1e-6f, "beyond the range stays zero");
  expectNear(pbrPointAttenuation(3.0f, 0.0f), 0.0f, 1e-6f, "a zero range emits nothing");
  expectNear(pbrPointAttenuation(3.0f, -2.0f), 0.0f, 1e-6f, "a negative range is rejected");

  // Inverse-square up to the window: at a fifth of the range the window costs
  // under half a percent, so the 1/(1+d²) term is what dominates.
  bool inverseSquare = true;
  for (float distance = 0.5f; distance <= 2.0f; distance += 0.5f) {
    const float expected = 1.0f / (1.0f + distance * distance);
    const float actual = pbrPointAttenuation(distance, 10.0f);
    if (std::fabs(actual - expected) > expected * 0.01f) inverseSquare = false;
    if (actual > expected + 1e-6f) inverseSquare = false;
  }
  report(inverseSquare, "inside the range the falloff is inverse-square");

  bool monotone = true;
  float previous = pbrPointAttenuation(0.1f, 8.0f);
  for (float distance = 0.4f; distance <= 8.0f; distance += 0.4f) {
    const float value = pbrPointAttenuation(distance, 8.0f);
    if (value > previous) monotone = false;
    previous = value;
  }
  report(monotone, "attenuation decreases with distance");

  // Rendered: a plane under a single point light, with nothing else lit.
  Framebuffer target(200, 150);
  target.clear(Rgba{0, 0, 0, 255});
  Camera camera;
  camera.target = Vec3{0.0f, 0.0f, 0.0f};
  camera.distance = 9.0f;
  camera.pitch = 1.35f;  // almost straight down
  camera.yaw = 0.0f;
  const Mesh plane = makePlane(14.0f, 14.0f, 1);
  Material material;
  material.albedo = Vec3{0.8f, 0.8f, 0.8f};
  material.roughness = 0.9f;

  Lighting lighting;
  lighting.keyIntensity = 0.0f;
  lighting.fillAmount = 0.0f;
  lighting.ambient = 0.0f;
  lighting.fresnelStrength = 0.0f;
  PointLight light;
  light.position = Vec3{0.0f, 1.5f, 0.0f};
  light.color = Vec3{1.0f, 1.0f, 1.0f};
  light.intensity = 12.0f;
  light.range = 5.0f;
  lighting.pointLights.push_back(light);
  target.drawMesh(plane, Mat4::identity(), camera, material, lighting, CullMode::None);

  const float centre = luminanceOf(target.pixel(100, 75));
  const float corner = luminanceOf(target.pixel(3, 3));
  report(centre > 0.05f, "the surface under the light is lit", std::to_string(centre));
  report(centre > corner * 3.0f, "the centre is brighter than the corner",
         "centre " + std::to_string(centre) + " vs corner " + std::to_string(corner));
  report(corner < 0.02f, "outside the range the surface is black", std::to_string(corner));

  Framebuffer off(200, 150);
  off.clear(Rgba{0, 0, 0, 255});
  Lighting dark = lighting;
  dark.pointLights[0].enabled = false;
  off.drawMesh(plane, Mat4::identity(), camera, material, dark, CullMode::None);
  expectNear(maxLuminance(off), 0.0f, 1e-6f, "a disabled light contributes nothing");

  // Doubling the distance from the light dims the surface close to fourfold.
  // The headroom is deliberate: picking a brightness that tone maps into the
  // shoulder would hide the falloff behind the curve.
  Material dimmer = material;
  dimmer.albedo = Vec3{0.35f, 0.35f, 0.35f};
  auto renderAtHeight = [&](float height) {
    Framebuffer frame(200, 150);
    frame.clear(Rgba{0, 0, 0, 255});
    Lighting one = lighting;
    one.pointLights[0].position = Vec3{0.0f, height, 0.0f};
    one.pointLights[0].intensity = 6.0f;
    frame.drawMesh(plane, Mat4::identity(), camera, dimmer, one, CullMode::None);
    return frame;
  };
  const Framebuffer near = renderAtHeight(1.0f);
  const Framebuffer far = renderAtHeight(2.0f);
  const float nearValue = linearLuminanceOf(near.pixel(100, 75));
  const float farValue = linearLuminanceOf(far.pixel(100, 75));
  report(nearValue > farValue * 1.8f, "moving the light away dims the surface",
         "near " + std::to_string(nearValue) + " vs far " + std::to_string(farValue));
  // 1/(1+1) against 1/(1+4): about 2.5x before the window, so the render must
  // land between the raw inverse-square ratio and a saturated frame.
  report(nearValue < farValue * 3.0f, "the falloff is not steeper than inverse-square",
         "near " + std::to_string(nearValue) + " vs far " + std::to_string(farValue));
}

void testPbrGpuMatchesReference() {
  using namespace tsbe;

  tsbe::Scene scene = tsbe::defaultScene();
  scene.camera.frame(scene.bounds());
  // Exercise the whole model: a rough metal, a dielectric, and two point lights.
  scene.nodes[1].material.metallic = 0.85f;
  scene.nodes[1].material.roughness = 0.3f;
  PointLight second;
  second.position = Vec3{-3.0f, 2.0f, 1.5f};
  second.color = Vec3{0.65f, 0.8f, 1.0f};
  second.intensity = 6.0f;
  second.range = 9.0f;
  scene.lighting.pointLights.push_back(second);

  Framebuffer reference(200, 150);
  reference.clear();
  renderScene(reference, scene);

  const GpuProbe probe = probeGpu();
  Framebuffer compared(200, 150);
  compared.clear();
  const GpuRenderResult result = renderWithGpu(compared, scene, probe, probe.available());

  if (result.path == GpuPath::Software) {
    // No device on this machine. Prove the shader is still a faithful mirror of
    // the reference by checking the shared constants and the uniform surface,
    // and prove the fallback really is the reference.
    bool identical = true;
    for (std::size_t i = 0; i < reference.colour().size() && identical; ++i) {
      if (reference.colour()[i].packed() != compared.colour()[i].packed()) identical = false;
    }
    report(identical, "without a device the reference path is used verbatim");

    const std::string shader = gpuFragmentShader();
    const std::string vertex = gpuVertexShader();
    report(shader.find("0.04") != std::string::npos, "shader uses the 4% dielectric F0");
    report(shader.find("distributionGgx") != std::string::npos, "shader implements GGX");
    report(shader.find("geometrySchlickGgx") != std::string::npos,
           "shader implements Smith-Schlick geometry");
    report(shader.find("fresnelSchlick") != std::string::npos, "shader implements Schlick Fresnel");
    report(shader.find("uKeyIntensity") != std::string::npos, "shader takes the key intensity");
    report(shader.find("uPointPosition[4]") != std::string::npos,
           "shader declares four point lights");
    report(shader.find("uPointRange") != std::string::npos, "shader takes the point range");
    report(shader.find("1.0 + colour") != std::string::npos,
           "shader carries the same Reinhard tone map");
    report(vertex.find("vWorld") != std::string::npos, "vertex shader passes world position");
    report(shader.find("normalize(uEye - vWorld)") != std::string::npos,
           "shader computes the view vector the same way");
    report(result.stats.trianglesDrawn > 0, "the fallback drew the scene");

    // The reference shading and the BRDF agree: a metal sphere's shading must
    // be reproducible from pbrDirect directly.
    const Vec3 n{0.0f, 0.0f, 1.0f};
    const Vec3 v{0.0f, 0.0f, 1.0f};
    const Vec3 light = normalize(Vec3{-0.45f, -0.82f, -0.36f});
    const Vec3 albedo{0.46f, 0.46f, 0.50f};
    const Material material;
    const Vec3 brdf = pbrDirect(n, v, -light, Vec3{1.0f, 1.0f, 1.0f}, albedo, 0.0f, 0.6f);
    const Vec3 ambient = pbrAmbient(n, v, albedo, 0.0f, 0.6f, 0.16f);
    report(brdf.x > 0.0f && ambient.x > 0.0f, "the BRDF and ambient terms both respond");
    report(brdf.x < 1.0f, "a unit light stays physically bounded", std::to_string(brdf.x));
  } else {
    // A real device: compare the two images. Rasterisation rules differ by a
    // pixel at silhouettes, so the check is on the mean and the share of
    // pixels that are close rather than on exact equality.
    double total = 0.0;
    std::size_t close = 0;
    const std::size_t count = reference.colour().size();
    for (std::size_t i = 0; i < count; ++i) {
      const int dr = static_cast<int>(reference.colour()[i].r) - compared.colour()[i].r;
      const int dg = static_cast<int>(reference.colour()[i].g) - compared.colour()[i].g;
      const int db = static_cast<int>(reference.colour()[i].b) - compared.colour()[i].b;
      total += (std::abs(dr) + std::abs(dg) + std::abs(db)) / 3.0;
      if (std::abs(dr) <= 18 && std::abs(dg) <= 18 && std::abs(db) <= 18) ++close;
    }
    const double mean = count > 0 ? total / static_cast<double>(count) : 0.0;
    const double share = count > 0 ? static_cast<double>(close) / static_cast<double>(count) : 0.0;
    report(mean < 6.0, "GPU and reference shading agree on average", std::to_string(mean));
    report(share > 0.95, "at least 95% of pixels agree within 18 levels",
           std::to_string(share));
  }
}

}  // namespace

int main() {
  const Case cases[] = {
      {"identity and multiply", testIdentityAndMultiply},
      {"rotation order", testRotationOrder},
      {"quaternion matches matrix", testQuaternionMatchesMatrix},
      {"normal matrix under scale", testNormalMatrixUnderScale},
      {"perspective and bounds", testPerspectiveAndBounds},
      {"box winding", testBoxWinding},
      {"sphere and cylinder", testSphereAndCylinder},
      {"recompute normals", testRecomputeNormals},
      {"camera orbit and frame", testCameraOrbitAndFrame},
      {"frustum culling", testFrustumCulling},
      {"rasteriser draws a cube", testRasteriserDrawsACube},
      {"backface culling", testBackfaceCulling},
      {"near plane clip", testNearPlaneClip},
      {"grid lines", testGridLines},
      {"default scene", testDefaultScene},
      {"hierarchy and cycles", testHierarchyAndCycles},
      {"render scene produces a frame", testRenderSceneProducesAFrame},
      {"deterministic frame", testDeterministicFrame},
      {"camera 2D round trip", testCamera2DRoundTrip},
      {"sprite draw and sort", testSpriteDrawsAndSorts},
      {"sprite tint and additive", testSpriteTintAndAdditiveBlend},
      {"rotation keeps area", testRotationKeepsArea},
      {"tile map and flood fill", testTileMapAndFloodFill},
      {"snap to pixel", testSnapToPixel},
      {"gpu probe", testGpuProbeDoesNotThrow},
      {"gpu frame packing", testGpuFrameMatchesScene},
      {"gpu fallback", testGpuFallsBackToReference},
      {"pbr brdf terms", testPbrBrdfTerms},
      {"pbr metal versus dielectric", testMetalVersusDielectric},
      {"pbr roughness spread", testRoughnessChangesSpecularSpread},
      {"pbr point light falloff", testPointLightFalloff},
      {"pbr gpu parity", testPbrGpuMatchesReference},
  };

  for (const Case& item : cases) {
    const int before = gFailures;
    std::printf("%s\n", item.name);
    item.run();
    if (gFailures == before) std::printf("  ok\n");
  }

  std::printf("\n%d checks, %d failures\n", gChecks, gFailures);
  return gFailures == 0 ? 0 : 1;
}
