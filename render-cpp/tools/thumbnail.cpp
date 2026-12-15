// Renders a scene to a PPM.
//
// Used by the build pipeline to produce the project thumbnail without a GPU, and
// by a person debugging the reference path:
//
//   tsbe_render_thumbnail out.ppm [width] [height]
//
// The output is a plain P6 PPM; anything can convert it (ImageMagick, ffmpeg,
// even a browser via a data URL) so the tool has no image dependency.

#include <cstdio>
#include <cstdlib>

#include "tsbe/framebuffer.hpp"
#include "tsbe/scene.hpp"

int main(int argc, char** argv) {
  const char* path = argc > 1 ? argv[1] : "thumbnail.ppm";
  const int width = argc > 2 ? std::atoi(argv[2]) : 512;
  const int height = argc > 3 ? std::atoi(argv[3]) : 512;

  tsbe::Scene scene = tsbe::defaultScene();
  scene.camera.frame(scene.bounds());
  scene.camera.pitch = 0.42f;

  tsbe::Framebuffer target(width, height);
  target.clear(tsbe::Rgba::fromHex(0x0a0a0b));
  const tsbe::RenderStats stats = tsbe::renderScene(target, scene);

  if (!target.writePpm(path)) {
    std::fprintf(stderr, "could not write %s\n", path);
    return 1;
  }
  std::printf("%s %dx%d — %llu tris, %llu pixels\n", path, width, height,
              static_cast<unsigned long long>(stats.trianglesDrawn),
              static_cast<unsigned long long>(stats.pixelsCovered));
  return 0;
}
