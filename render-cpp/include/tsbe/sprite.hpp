#pragma once
// 2D rendering: sprite batching, tile maps and screen-space framing.
//
// The 2D path is for top-down, isometric and 2.5D games. It is an orthographic
// camera plus one texture-free quad pipeline, so a browser and the CPU reference
// path can share the same batching decisions.
//
// Batching model: a SpriteBatch collects quads that share a texture page and a
// blend mode, then submits them as one draw. Changing either starts a new batch.
// The CPU path draws the same batches directly into the framebuffer.

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string>
#include <utility>
#include <vector>

#include "tsbe/framebuffer.hpp"
#include "tsbe/math.hpp"

namespace tsbe {

struct Colour {
  float r = 1.0f;
  float g = 1.0f;
  float b = 1.0f;
  float a = 1.0f;

  static Colour fromHex(std::uint32_t hex, float alpha = 1.0f) {
    return {static_cast<float>((hex >> 16) & 0xFF) / 255.0f,
            static_cast<float>((hex >> 8) & 0xFF) / 255.0f,
            static_cast<float>(hex & 0xFF) / 255.0f, alpha};
  }

  Colour withAlpha(float alpha) const { return {r, g, b, alpha}; }
};

enum class BlendMode : std::uint8_t { Opaque = 0, Alpha = 1, Additive = 2 };

struct Sprite {
  // Destination rectangle in world units.
  Vec2 position;
  Vec2 size{1.0f, 1.0f};
  // Normalised source rectangle in the atlas: 0,0 is the top left.
  Vec2 uvMin{0.0f, 0.0f};
  Vec2 uvMax{1.0f, 1.0f};
  // Rotation about the sprite centre, in radians.
  float rotation = 0.0f;
  Colour tint;
  // Sort key within a batch: lower draws first.
  int layer = 0;
  // Atlas page this sprite samples.
  std::uint16_t page = 0;
  BlendMode blend = BlendMode::Alpha;
};

// An orthographic 2D camera. `center` is the world point at the middle of the
// view; `pixelsPerUnit` converts world units to framebuffer pixels.
struct Camera2D {
  Vec2 center{0.0f, 0.0f};
  float viewHeightUnits = 12.0f;
  float pixelsPerUnit = 40.0f;
  // Set by snapToPixels to keep edges on the device grid.
  bool pixelSnap = true;

  Mat4 viewProjection(int framebufferWidth, int framebufferHeight) const {
    const float aspect =
        framebufferHeight > 0 ? static_cast<float>(framebufferWidth) /
                                    static_cast<float>(framebufferHeight)
                              : 1.0f;
    const float halfHeight = viewHeightUnits * 0.5f;
    const float halfWidth = halfHeight * aspect;
    return Mat4::orthographic(center.x - halfWidth, center.x + halfWidth,
                              center.y - halfHeight, center.y + halfHeight, -1.0f, 1.0f);
  }

  Vec2 worldToPixel(const Vec2& world, int framebufferWidth, int framebufferHeight) const {
    const Vec3 ndc = viewProjection(framebufferWidth, framebufferHeight).transformPoint(
        Vec3{world.x, world.y, 0.0f});
    return {(ndc.x * 0.5f + 0.5f) * static_cast<float>(framebufferWidth),
            (0.5f - ndc.y * 0.5f) * static_cast<float>(framebufferHeight)};
  }

  Vec2 pixelToWorld(float x, float y, int framebufferWidth, int framebufferHeight) const {
    const float aspect =
        framebufferHeight > 0 ? static_cast<float>(framebufferWidth) /
                                    static_cast<float>(framebufferHeight)
                              : 1.0f;
    const float halfHeight = viewHeightUnits * 0.5f;
    const float halfWidth = halfHeight * aspect;
    const float ndcX = (x / static_cast<float>(framebufferWidth)) * 2.0f - 1.0f;
    const float ndcY = 1.0f - (y / static_cast<float>(framebufferHeight)) * 2.0f;
    return {center.x + ndcX * halfWidth, center.y + ndcY * halfHeight};
  }
};

struct BatchStats {
  std::uint32_t batches = 0;
  std::uint32_t sprites = 0;
  std::uint64_t quads = 0;
};

// Collects sprites, sorts them, and emits batches. The sort is stable by layer,
// then by submission order, so a scene with equal layers keeps authoring order.
class SpriteBatch {
 public:
  void reserve(std::size_t count) { sprites_.reserve(count); }
  void clear() { sprites_.clear(); }
  void add(const Sprite& sprite) { sprites_.push_back(sprite); }
  std::size_t size() const { return sprites_.size(); }

  // Number of batches the current contents would produce. A batch breaks when
  // the page or blend mode changes after sorting.
  std::uint32_t batchCount() const {
    if (sprites_.empty()) return 0;
    std::vector<Sprite> sorted = sprites_;
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const Sprite& a, const Sprite& b) { return a.layer < b.layer; });
    std::uint32_t batches = 1;
    for (std::size_t i = 1; i < sorted.size(); ++i) {
      if (sorted[i].page != sorted[i - 1].page || sorted[i].blend != sorted[i - 1].blend) {
        ++batches;
      }
    }
    return batches;
  }

  // Draws into a framebuffer. Translucent sprites are sorted back to front by
  // depth, which for a 2D camera means by layer.
  BatchStats draw(Framebuffer& target, const Camera2D& camera) const;

 private:
  std::vector<Sprite> sprites_;
};

// A tile grid with a per-tile atlas index. Stored as a flat row-major array so a
// map can be serialised as one integer per tile.
class TileMap {
 public:
  TileMap(int width, int height, float tileSize = 1.0f)
      : width_(width > 0 ? width : 1),
        height_(height > 0 ? height : 1),
        tileSize_(tileSize),
        tiles_(static_cast<std::size_t>(width_) * static_cast<std::size_t>(height_), -1) {}

  int width() const { return width_; }
  int height() const { return height_; }
  float tileSize() const { return tileSize_; }

  bool inBounds(int x, int y) const {
    return x >= 0 && y >= 0 && x < width_ && y < height_;
  }

  int at(int x, int y) const {
    return inBounds(x, y) ? tiles_[static_cast<std::size_t>(y) * width_ + x] : -1;
  }

  void set(int x, int y, int tile) {
    if (inBounds(x, y)) tiles_[static_cast<std::size_t>(y) * width_ + x] = tile;
  }

  bool empty(int x, int y) const { return at(x, y) < 0; }

  // Appends one sprite per non-empty tile. `atlasColumns` and `atlasRows` map a
  // tile index to its normalised source rectangle.
  void appendSprites(SpriteBatch& batch, int atlasColumns, int atlasRows, int layer = 0) const {
    if (atlasColumns <= 0 || atlasRows <= 0) return;
    const float u = 1.0f / static_cast<float>(atlasColumns);
    const float v = 1.0f / static_cast<float>(atlasRows);
    for (int y = 0; y < height_; ++y) {
      for (int x = 0; x < width_; ++x) {
        const int tile = at(x, y);
        if (tile < 0) continue;
        Sprite sprite;
        sprite.position = {static_cast<float>(x) * tileSize_, -static_cast<float>(y) * tileSize_};
        sprite.size = {tileSize_, tileSize_};
        const int column = tile % atlasColumns;
        const int row = tile / atlasColumns;
        sprite.uvMin = {static_cast<float>(column) * u, static_cast<float>(row) * v};
        sprite.uvMax = {static_cast<float>(column + 1) * u, static_cast<float>(row + 1) * v};
        sprite.layer = layer;
        batch.add(sprite);
      }
    }
  }

  // Breadth-first flood fill, bounded so a large map cannot stall a frame.
  // Returns the number of tiles changed.
  int floodFill(int startX, int startY, int replacement, int limit = 4096) {
    const int original = at(startX, startY);
    if (original == replacement) return 0;
    std::vector<std::pair<int, int>> frontier{{startX, startY}};
    int changed = 0;
    while (!frontier.empty() && changed < limit) {
      const auto [x, y] = frontier.back();
      frontier.pop_back();
      if (!inBounds(x, y) || at(x, y) != original) continue;
      set(x, y, replacement);
      ++changed;
      frontier.push_back({x + 1, y});
      frontier.push_back({x - 1, y});
      frontier.push_back({x, y + 1});
      frontier.push_back({x, y - 1});
    }
    return changed;
  }

 private:
  int width_;
  int height_;
  float tileSize_;
  std::vector<int> tiles_;
};

// Maps a world distance to whole pixels so tile seams stay sharp on a phone.
inline float snapToPixel(float value, float pixelsPerUnit) {
  if (pixelsPerUnit <= 0.0f) return value;
  return std::round(value * pixelsPerUnit) / pixelsPerUnit;
}

}  // namespace tsbe
