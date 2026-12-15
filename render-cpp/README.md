# TSBE render-cpp

The C++ side of the TSBE renderer: maths, mesh primitives, an orbit camera with
frustum culling, a scene graph, and a software rasteriser that mirrors the
WebGL2 shader.

## Why a CPU rasteriser in a GPU engine

The viewport draws through WebGL2. The software path exists so the same scene can
be rendered without a driver:

- project thumbnails and share images, produced at publish time;
- CI image tests, which would otherwise need a GPU runner;
- a reference for the shader, so a lighting change can be compared pixel by pixel.

Both paths use the same `Mesh`, `Material` and `Camera` types, and the same
Reinhard tone map, so a difference between them is a bug rather than a style.

## Layout

| Path | Contents |
| --- | --- |
| `include/tsbe/math.hpp` | Column-major `Mat4`, `Vec2/3/4`, `Quat`, `Aabb`, ray/plane |
| `include/tsbe/mesh.hpp` | `Mesh`, normal rebuild, plane/box/sphere/cylinder |
| `include/tsbe/camera.hpp` | Orbit camera, view/projection, frustum planes, NDC projection |
| `include/tsbe/framebuffer.hpp` | Colour + depth buffers, material, lighting, stats |
| `include/tsbe/scene.hpp` | `Node`, `Scene`, hierarchy, default studio scene, `renderScene` |
| `src/framebuffer.cpp` | Clip, rasterise, shade, debug lines |
| `tests/render_tests.cpp` | 18 test groups, 68 checks, no framework dependency |
| `tools/thumbnail.cpp` | Renders the default scene to a PPM |

## Build

CMake is the supported build, but the sources also compile with a bare compiler
because the headers are self-contained:

```sh
g++ -std=c++20 -O2 -Wall -Wextra -Wpedantic -Wshadow -Wconversion \
    -Iinclude src/framebuffer.cpp tests/render_tests.cpp -o render_tests
./render_tests

g++ -std=c++20 -O2 -Iinclude src/framebuffer.cpp tools/thumbnail.cpp -o thumbnail
./thumbnail thumbnail.ppm 512 512
```

## Conventions

- **Column-major matrices**, element `(row, column)` at `m[column * 4 + row]`, so
  a matrix uploads to WebGL unchanged.
- **Right-handed, depth in [-1, 1]**, the OpenGL convention.
- **Counter-clockwise front faces** when viewed from outside. Every primitive
  enforces this, and a test checks it per triangle.
- **Colour is linear in the pipeline and sRGB at the edges**; `Rgba::fromLinear`
  is the only place gamma is applied.
- **Y is up.** Screen space flips it, which is why a front face has negative
  signed area in the rasteriser.

## Limits, stated honestly

- The software path clips only the near plane. Whole-mesh frustum culling in
  `renderScene` keeps that sufficient for a scene the studio can author; it is
  not a general-purpose clipper.
- Lighting is one directional key, one fill direction and a constant ambient
  term. There are no shadows, no IBL and no transparency.
- There is no GPU backend in this directory yet. The WebGL2 path lives in
  `engine-shell/ui-kit/studio/scene3d.ts`; moving it behind this API is the next
  step, not something this directory claims to have done.
