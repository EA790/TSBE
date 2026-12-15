#pragma once
// Scene description for the C++ renderer.
//
// A Scene is a flat ordered list of Nodes. The order is draw order, which for an
// opaque, depth-tested pass only matters for determinism in image tests.
//
// The Rust session owns the authoritative scene in the studio. This type is the
// renderer's mirror of it: the bridge copies nodes across, the renderer draws
// them, and nothing here mutates gameplay state. Keeping that boundary explicit
// is what stops the two representations drifting.

#include <cstdint>
#include <string>
#include <vector>

#include "tsbe/camera.hpp"
#include "tsbe/framebuffer.hpp"
#include "tsbe/math.hpp"
#include "tsbe/mesh.hpp"

namespace tsbe {

enum class NodeKind : std::uint8_t { Mesh = 0, Light = 1, Camera = 2, Empty = 3 };

struct Node {
  std::uint32_t id = 0;
  std::uint32_t parent = 0;  // 0 means root
  std::string name;
  NodeKind kind = NodeKind::Empty;
  bool visible = true;

  Vec3 translation{0.0f, 0.0f, 0.0f};
  Quat rotation;
  Vec3 scale{1.0f, 1.0f, 1.0f};

  Material material;
  int meshIndex = -1;

  Mat4 localMatrix() const {
    return Mat4::translation(translation) * rotation.toMat4() * Mat4::scaling(scale);
  }
};

struct SceneNodeStats {
  std::uint32_t meshes = 0;
  std::uint32_t lights = 0;
  std::uint32_t cameras = 0;
  std::uint32_t hidden = 0;
  std::uint64_t triangles = 0;
  std::uint64_t vertices = 0;
};

class Scene {
 public:
  std::vector<Node> nodes;
  std::vector<Mesh> meshes;
  Camera camera;
  Lighting lighting;
  std::uint32_t selected = 0;

  // Appends a mesh and returns its index.
  int addMesh(Mesh mesh) {
    meshes.push_back(std::move(mesh));
    return static_cast<int>(meshes.size()) - 1;
  }

  Node& addNode(Node node) {
    node.id = nextId_++;
    nodes.push_back(std::move(node));
    return nodes.back();
  }

  Node* find(std::uint32_t id) {
    for (Node& node : nodes) {
      if (node.id == id) return &node;
    }
    return nullptr;
  }

  const Node* find(std::uint32_t id) const {
    for (const Node& node : nodes) {
      if (node.id == id) return &node;
    }
    return nullptr;
  }

  bool remove(std::uint32_t id) {
    for (std::size_t i = 0; i < nodes.size(); ++i) {
      if (nodes[i].id != id) continue;
      nodes.erase(nodes.begin() + static_cast<std::ptrdiff_t>(i));
      // Orphaned children move to the root rather than disappearing.
      for (Node& node : nodes) {
        if (node.parent == id) node.parent = 0;
      }
      if (selected == id) selected = 0;
      return true;
    }
    return false;
  }

  // World matrix by walking parents. Cycles are rejected at insertion, so this
  // is bounded by the tree depth; the guard is belt and braces.
  Mat4 worldMatrix(const Node& node) const {
    Mat4 result = node.localMatrix();
    std::uint32_t parent = node.parent;
    int guard = 0;
    while (parent != 0 && guard++ < 64) {
      const Node* ancestor = find(parent);
      if (!ancestor) break;
      result = ancestor->localMatrix() * result;
      parent = ancestor->parent;
    }
    return result;
  }

  // Refuses a parent that would create a cycle.
  bool reparent(std::uint32_t childId, std::uint32_t parentId) {
    if (childId == parentId) return false;
    std::uint32_t walk = parentId;
    int guard = 0;
    while (walk != 0 && guard++ < 64) {
      const Node* node = find(walk);
      if (!node) return false;
      if (node->id == childId) return false;
      walk = node->parent;
    }
    Node* child = find(childId);
    if (!child) return false;
    child->parent = parentId;
    return true;
  }

  Aabb bounds() const {
    Aabb box;
    bool first = true;
    for (const Node& node : nodes) {
      if (!node.visible || node.meshIndex < 0) continue;
      const Mesh& mesh = meshes[static_cast<std::size_t>(node.meshIndex)];
      if (mesh.empty()) continue;
      const Aabb local = mesh.bounds().transformed(worldMatrix(node));
      if (first) {
        box = local;
        first = false;
      } else {
        box.minimum = min(box.minimum, local.minimum);
        box.maximum = max(box.maximum, local.maximum);
      }
    }
    return box;
  }

  SceneNodeStats stats() const {
    SceneNodeStats out;
    for (const Node& node : nodes) {
      if (!node.visible) { ++out.hidden; continue; }
      switch (node.kind) {
        case NodeKind::Mesh: ++out.meshes; break;
        case NodeKind::Light: ++out.lights; break;
        case NodeKind::Camera: ++out.cameras; break;
        case NodeKind::Empty: break;
      }
      if (node.meshIndex >= 0 && node.meshIndex < static_cast<int>(meshes.size())) {
        out.triangles += meshes[static_cast<std::size_t>(node.meshIndex)].triangleCount();
        out.vertices += meshes[static_cast<std::size_t>(node.meshIndex)].vertexCount();
      }
    }
    return out;
  }

  std::uint32_t nextId() const { return nextId_; }

 private:
  std::uint32_t nextId_ = 1;
};

// Builds the same default scene the studio opens with: a ground grid, a 2 m
// cube, a key light and a camera. Keeping it here means the reference renderer
// and the interactive viewport start from identical content.
inline Scene defaultScene() {
  Scene scene;
  Node grid;
  grid.name = "Grid";
  grid.kind = NodeKind::Mesh;
  grid.meshIndex = scene.addMesh(makePlane(24.0f, 24.0f, 1));
  scene.addNode(grid);

  Node cube;
  cube.name = "Cube";
  cube.kind = NodeKind::Mesh;
  cube.translation = Vec3{0.0f, 1.0f, 0.0f};
  cube.meshIndex = scene.addMesh(makeBox(2.0f, 2.0f, 2.0f, 1));
  cube.material.albedo = Vec3{0.46f, 0.46f, 0.50f};
  // addNode assigns the id, so the selection must be read back from the stored
  // node rather than the temporary, whose id is still zero.
  scene.selected = scene.addNode(cube).id;

  Node light;
  light.name = "Key Light";
  light.kind = NodeKind::Light;
  light.translation = Vec3{3.0f, 5.0f, 4.0f};
  scene.addNode(light);
  // The light node above is the key, which is directional. A warm point light
  // at the same place gives the metal and roughness sliders something to show:
  // a directional light has no position, so it cannot produce a local falloff.
  PointLight point;
  point.position = light.translation;
  point.color = Vec3{1.0f, 0.93f, 0.84f};
  point.intensity = 9.0f;
  point.range = 14.0f;
  scene.lighting.pointLights.push_back(point);

  Node camera;
  camera.name = "Camera";
  camera.kind = NodeKind::Camera;
  camera.translation = Vec3{0.0f, 2.0f, 7.0f};
  scene.addNode(camera);
  return scene;
}

// Draws every visible mesh, the ground grid and the selection wireframe.
// Returns the stats for the frame so the caller can surface a triangle count.
inline RenderStats renderScene(Framebuffer& target, const Scene& scene) {
  target.resetStats();
  const Mat4 viewProjection = scene.camera.viewProjection(target.aspect());
  const Frustum frustum = Frustum::fromViewProjection(viewProjection);

  // Ground grid: 1 m minor lines over 24 m, with an emphasis every 5 m.
  const Rgba minor = Rgba::fromHex(0x26262a);
  const Rgba major = Rgba::fromHex(0x36363c);
  const Rgba axisX = Rgba::fromHex(0x5a3a3a);
  const Rgba axisZ = Rgba::fromHex(0x2f4460);
  for (int i = -12; i <= 12; ++i) {
    const float p = static_cast<float>(i);
    const Rgba& alongZ = i == 0 ? axisX : (i % 5 == 0 ? major : minor);
    const Rgba& alongX = i == 0 ? axisZ : (i % 5 == 0 ? major : minor);
    target.drawLine(Vec3{p, 0.0f, -12.0f}, Vec3{p, 0.0f, 12.0f}, alongZ, viewProjection);
    target.drawLine(Vec3{-12.0f, 0.0f, p}, Vec3{12.0f, 0.0f, p}, alongX, viewProjection);
  }

  for (const Node& node : scene.nodes) {
    if (!node.visible || node.kind != NodeKind::Mesh) continue;
    if (node.meshIndex < 0 || node.meshIndex >= static_cast<int>(scene.meshes.size())) continue;
    const Mesh& mesh = scene.meshes[static_cast<std::size_t>(node.meshIndex)];
    if (mesh.empty()) continue;
    const Mat4 world = scene.worldMatrix(node);
    if (!frustum.intersects(mesh.bounds().transformed(world))) {
      target.stats().trianglesCulled += mesh.triangleCount();
      continue;
    }
    Material material = node.material;
    if (node.id == scene.selected) material.albedo = material.albedo * 1.08f;
    target.drawMesh(mesh, world, scene.camera, material, scene.lighting, CullMode::Back);
  }
  return target.stats();
}

}  // namespace tsbe
