// 2D sprite batch implementation.
//
// Sprites are drawn as two triangles each, with a source rectangle standing in
// for a texture sample. The CPU path ignores the uv values (there is no atlas to
// sample) but still honours size, rotation, tint and layer, so a game that looks
// right here will batch correctly on the GPU where the uv does matter.

#include "tsbe/sprite.hpp"

#include <algorithm>
#include <cmath>

namespace tsbe {

namespace {

// Alpha-blends one pixel. Additive adds the source colour without touching
// alpha, which is how glows and muzzle flashes are drawn.
inline void blendPixel(Rgba& destination, const Colour& source, BlendMode mode) {
  const float a = clampf(source.a, 0.0f, 1.0f);
  if (mode == BlendMode::Opaque) {
    destination.r = static_cast<std::uint8_t>(clampf(source.r, 0.0f, 1.0f) * 255.0f + 0.5f);
    destination.g = static_cast<std::uint8_t>(clampf(source.g, 0.0f, 1.0f) * 255.0f + 0.5f);
    destination.b = static_cast<std::uint8_t>(clampf(source.b, 0.0f, 1.0f) * 255.0f + 0.5f);
    destination.a = 255;
    return;
  }
  if (a <= 0.0f) return;
  const float dr = static_cast<float>(destination.r) / 255.0f;
  const float dg = static_cast<float>(destination.g) / 255.0f;
  const float db = static_cast<float>(destination.b) / 255.0f;
  auto toByte = [](float v) {
    return static_cast<std::uint8_t>(clampf(v, 0.0f, 1.0f) * 255.0f + 0.5f);
  };
  if (mode == BlendMode::Additive) {
    destination.r = toByte(dr + source.r * a);
    destination.g = toByte(dg + source.g * a);
    destination.b = toByte(db + source.b * a);
    return;
  }
  destination.r = toByte(dr * (1.0f - a) + source.r * a);
  destination.g = toByte(dg * (1.0f - a) + source.g * a);
  destination.b = toByte(db * (1.0f - a) + source.b * a);
  destination.a = 255;
}

}  // namespace

BatchStats SpriteBatch::draw(Framebuffer& target, const Camera2D& camera) const {
  BatchStats stats;
  if (sprites_.empty()) return stats;

  std::vector<Sprite> sorted = sprites_;
  // Stable so equal layers keep authoring order, which is what a level designer
  // expects when two sprites share a layer.
  std::stable_sort(sorted.begin(), sorted.end(),
                   [](const Sprite& a, const Sprite& b) { return a.layer < b.layer; });

  const float widthPixels = static_cast<float>(target.width());
  const float heightPixels = static_cast<float>(target.height());
  const float aspect = heightPixels > 0.0f ? widthPixels / heightPixels : 1.0f;
  const float halfHeight = camera.viewHeightUnits * 0.5f;
  const float halfWidth = halfHeight * aspect;
  // World units to pixels, uniform on both axes.
  const float scale = static_cast<float>(target.height()) / camera.viewHeightUnits;

  std::uint16_t currentPage = sorted.front().page;
  BlendMode currentBlend = sorted.front().blend;
  stats.batches = 1;

  for (const Sprite& sprite : sorted) {
    if (sprite.page != currentPage || sprite.blend != currentBlend) {
      ++stats.batches;
      currentPage = sprite.page;
      currentBlend = sprite.blend;
    }
    ++stats.sprites;
    ++stats.quads;

    // Centre-based rotation, then translate into camera space, then to pixels.
    const float c = std::cos(sprite.rotation);
    const float s = std::sin(sprite.rotation);
    const float hw = sprite.size.x * 0.5f;
    const float hh = sprite.size.y * 0.5f;
    const Vec2 corners[4] = {{-hw, -hh}, {hw, -hh}, {hw, hh}, {-hw, hh}};

    float minX = widthPixels;
    float minY = heightPixels;
    float maxX = 0.0f;
    float maxY = 0.0f;
    for (int i = 0; i < 4; ++i) {
      const float rx = corners[i].x * c - corners[i].y * s;
      const float ry = corners[i].x * s + corners[i].y * c;
      const float worldX = sprite.position.x + rx;
      const float worldY = sprite.position.y + ry;
      const float px = ((worldX - camera.center.x) / halfWidth * 0.5f + 0.5f) * widthPixels;
      const float py = (0.5f - (worldY - camera.center.y) / halfHeight * 0.5f) * heightPixels;
      const float sx = camera.pixelSnap ? std::floor(px) : px;
      const float sy = camera.pixelSnap ? std::floor(py) : py;
      minX = std::min(minX, sx);
      minY = std::min(minY, sy);
      maxX = std::max(maxX, sx);
      maxY = std::max(maxY, sy);
    }

    const int x0 = std::max(0, static_cast<int>(std::floor(minX)));
    const int y0 = std::max(0, static_cast<int>(std::floor(minY)));
    const int x1 = std::min(target.width() - 1, static_cast<int>(std::ceil(maxX)));
    const int y1 = std::min(target.height() - 1, static_cast<int>(std::ceil(maxY)));
    if (x0 > x1 || y0 > y1) continue;

    // Bayer-free point-in-quad test: sample the pixel centre in the sprite's own
    // rotated frame. Cheaper than two edge functions and exactly equivalent for
    // a parallelogram.
    for (int y = y0; y <= y1; ++y) {
      for (int x = x0; x <= x1; ++x) {
        const float px = static_cast<float>(x) + 0.5f;
        const float py = static_cast<float>(y) + 0.5f;
        // Back to world units relative to the sprite centre.
        const float dx = (px - minX) - (maxX - minX) * 0.5f;
        const float dy = (py - minY) - (maxY - minY) * 0.5f;
        const float lx = dx * c + dy * s;
        const float ly = -dx * s + dy * c;
        // hw/hh are already half-sizes in world units, so multiplying by the
        // world-to-pixel scale gives the half-extent in pixels. Halving again
        // would shrink every sprite to its inner quarter.
        if (std::fabs(lx) > hw * scale || std::fabs(ly) > hh * scale) continue;
        blendPixel(target.pixel(x, y), sprite.tint, sprite.blend);
      }
    }
  }
  return stats;
}

}  // namespace tsbe
