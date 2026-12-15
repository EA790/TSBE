// Renders a small material showcase to a PPM.
//
// The default scene is one cube on a plane: correct, but a poor illustration of
// what the renderer does. This tool builds a row of primitives with different
// PBR materials — dielectric, rough, metal, glossy — lit by the same key, fill
// and point light the editor uses, and writes the result through the software
// reference path. It's the source of docs/screenshots/viewport.png and the
// quickest way to eyeball a change to pbr.hpp without launching the studio.
//
//   tsbe_scene_shot out.ppm [width] [height]
//
// Output is a plain P6 PPM, same as tools/thumbnail.cpp: no image library, and
// anything can convert it (ffmpeg, ImageMagick, a browser).

#include <cstdio>
#include <cstdlib>

#include "tsbe/framebuffer.hpp"
#include "tsbe/scene.hpp"

namespace {

// One node with a mesh and a material, placed on the ground plane.
void place(tsbe::Scene& scene, const char* name, tsbe::Mesh mesh, float x, float z,
           const tsbe::Material& material) {
  tsbe::Node node;
  node.name = name;
  node.kind = tsbe::NodeKind::Mesh;
  node.translation = tsbe::Vec3{x, 0.0f, z};
  node.meshIndex = scene.addMesh(std::move(mesh));
  node.material = material;
  scene.addNode(node);
}

}  // namespace

int main(int argc, char** argv) {
  const char* path = argc > 1 ? argv[1] : "scene.ppm";
  const int width = argc > 2 ? std::atoi(argv[2]) : 1280;
  const int height = argc > 3 ? std::atoi(argv[3]) : 720;
  if (width < 64 || height < 64) {
    std::fprintf(stderr, "refusing to render %dx%d: too small to show anything\n", width,
                 height);
    return 2;
  }

  tsbe::Scene scene;
  scene.lighting.ambient = 0.17f;

  // Ground: a dark plane so the primitives read as objects, not floating shapes.
  tsbe::Material ground;
  ground.albedo = tsbe::Vec3{0.045f, 0.045f, 0.050f};
  ground.roughness = 0.85f;
  place(scene, "Ground", tsbe::makePlane(28.0f, 28.0f, 1), 0.0f, 0.0f, ground);

  // Left to right: a matte dielectric, a rough dielectric, a polished metal and
  // a cast-iron-ish semi-rough metal. The comparison is the point of the shot.
  tsbe::Material matte;
  matte.albedo = tsbe::Vec3{0.42f, 0.44f, 0.50f};
  matte.metallic = 0.0f;
  matte.roughness = 0.75f;
  place(scene, "Matte sphere", tsbe::makeSphere(0.75f, 24, 32), -2.6f, 0.0f, matte);

  tsbe::Material glossy;
  glossy.albedo = tsbe::Vec3{0.38f, 0.40f, 0.46f};
  glossy.metallic = 0.0f;
  glossy.roughness = 0.22f;
  place(scene, "Glossy sphere", tsbe::makeSphere(0.75f, 24, 32), -0.9f, 0.0f, glossy);

  tsbe::Material metal;
  metal.albedo = tsbe::Vec3{0.62f, 0.64f, 0.68f};
  metal.metallic = 1.0f;
  metal.roughness = 0.28f;
  place(scene, "Metal sphere", tsbe::makeSphere(0.75f, 24, 32), 0.9f, 0.0f, metal);

  tsbe::Material cast;
  cast.albedo = tsbe::Vec3{0.55f, 0.50f, 0.46f};
  cast.metallic = 0.85f;
  cast.roughness = 0.62f;
  place(scene, "Cast sphere", tsbe::makeSphere(0.75f, 24, 32), 2.6f, 0.0f, cast);

  // A box and a cylinder to show flat faces and a hard silhouette.
  tsbe::Material boxMaterial;
  boxMaterial.albedo = tsbe::Vec3{0.30f, 0.33f, 0.40f};
  boxMaterial.roughness = 0.45f;
  place(scene, "Box", tsbe::makeBox(1.0f, 1.0f, 1.0f, 1), -3.4f, 2.0f, boxMaterial);

  tsbe::Material cylinderMaterial;
  cylinderMaterial.albedo = tsbe::Vec3{0.33f, 0.36f, 0.42f};
  cylinderMaterial.metallic = 0.2f;
  cylinderMaterial.roughness = 0.35f;
  place(scene, "Cylinder", tsbe::makeCylinder(0.55f, 1.4f, 32), 3.4f, 1.8f,
        cylinderMaterial);

  // A warm point light close to the spheres, on top of the key and fill, so the
  // falloff and the specular highlight both show.
  tsbe::PointLight warm;
  warm.position = tsbe::Vec3{-1.8f, 3.2f, 2.6f};
  warm.color = tsbe::Vec3{1.0f, 0.93f, 0.84f};
  warm.intensity = 7.0f;
  warm.range = 16.0f;
  scene.lighting.pointLights.push_back(warm);

  scene.camera.target = tsbe::Vec3{0.0f, 0.62f, 0.0f};
  scene.camera.distance = 6.1f;
  scene.camera.yaw = 0.55f;
  scene.camera.pitch = 0.17f;

  tsbe::Framebuffer target(width, height);
  target.clear(tsbe::Rgba::fromHex(0x0a0a0b));
  const tsbe::RenderStats stats = tsbe::renderScene(target, scene);

  if (!target.writePpm(path)) {
    std::fprintf(stderr, "could not write %s\n", path);
    return 1;
  }
  std::printf("%s %dx%d — %llu tris, %llu fragments, %llu pixels\n", path, width, height,
              static_cast<unsigned long long>(stats.trianglesDrawn),
              static_cast<unsigned long long>(stats.fragmentsShaded),
              static_cast<unsigned long long>(stats.pixelsCovered));
  return 0;
}
