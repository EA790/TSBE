#pragma once
// Camera and view-frustum culling.
//
// The camera is an orbit rig, because that is what the studio's viewport is: a
// target, a distance, yaw/pitch and a vertical field of view. Producing the
// view-projection matrix is the only thing the drawing code needs from it.
//
// Frustum culling extracts six planes from the view-projection matrix and tests
// world-space AABBs against them. It is intentionally conservative: a box that
// straddles a plane is kept, because a false positive costs one draw call and a
// false negative is a visible hole.

#include <array>
#include <cmath>

#include "tsbe/math.hpp"

namespace tsbe {

struct Camera {
  Vec3 target{0.0f, 0.5f, 0.0f};
  float distance = 6.0f;
  // Yaw around +Y in radians, pitch above the horizon in radians.
  float yaw = 0.72f;
  float pitch = 0.42f;
  float fovYDegrees = 45.0f;
  float nearPlane = 0.05f;
  float farPlane = 200.0f;
  float minDistance = 0.35f;
  float maxDistance = 120.0f;
  // Pitch limits stop the camera flipping over the pole.
  float minPitch = -1.35f;
  float maxPitch = 1.45f;

  Vec3 eye() const {
    const float cp = std::cos(pitch);
    const Vec3 offset{cp * std::sin(yaw), std::sin(pitch), cp * std::cos(yaw)};
    return target + offset * distance;
  }

  Vec3 forward() const { return normalize(target - eye()); }

  Vec3 right() const { return normalize(cross(forward(), Vec3{0.0f, 1.0f, 0.0f})); }

  Vec3 up() const { return normalize(cross(right(), forward())); }

  Mat4 view() const { return Mat4::lookAt(eye(), target, Vec3{0.0f, 1.0f, 0.0f}); }

  Mat4 projection(float aspect) const {
    return Mat4::perspective(radians(fovYDegrees), aspect, nearPlane, farPlane);
  }

  Mat4 viewProjection(float aspect) const { return projection(aspect) * view(); }

  void orbit(float deltaYaw, float deltaPitch) {
    yaw += deltaYaw;
    pitch = clampf(pitch + deltaPitch, minPitch, maxPitch);
    // Keep yaw bounded so a long drag cannot accumulate float error.
    const float twoPi = 2.0f * kPi;
    yaw = std::fmod(yaw, twoPi);
    if (yaw < 0.0f) yaw += twoPi;
  }

  // Multiplicative dolly keeps each notch the same visual step at any distance.
  void dolly(float factor) {
    distance = clampf(distance * factor, minDistance, maxDistance);
  }

  void pan(float dx, float dy) {
    // Pan speed tracks distance so the scene moves with the cursor.
    const float scale = distance * 0.0016f;
    target += right() * (-dx * scale) + up() * (dy * scale);
  }

  void frame(const Aabb& box) {
    target = box.center();
    const float radius = length(box.extent());
    const float fov = radians(fovYDegrees);
    distance = clampf(radius / std::tan(fov * 0.5f) * 1.35f, minDistance, maxDistance);
  }

  void reset() {
    *this = Camera{};
  }
};

// A plane in the form n·p + d >= 0 for points inside the frustum.
struct Plane {
  Vec3 normal{0.0f, 1.0f, 0.0f};
  float d = 0.0f;

  float distanceTo(const Vec3& p) const { return dot(normal, p) + d; }
};

struct Frustum {
  std::array<Plane, 6> planes{};

  // Gribb-Hartmann extraction. Rows are read from the column-major matrix, then
  // normalised so `distanceTo` returns true world units.
  static Frustum fromViewProjection(const Mat4& vp) {
    Frustum out;
    auto row = [&](int r) { return Vec4{vp.at(r, 0), vp.at(r, 1), vp.at(r, 2), vp.at(r, 3)}; };
    const Vec4 r0 = row(0);
    const Vec4 r1 = row(1);
    const Vec4 r2 = row(2);
    const Vec4 r3 = row(3);
    auto set = [&](int index, const Vec4& p) {
      const Vec3 n{p.x, p.y, p.z};
      const float len = length(n);
      out.planes[index].normal = len > kEpsilon ? n / len : Vec3{0.0f, 1.0f, 0.0f};
      out.planes[index].d = len > kEpsilon ? p.w / len : 0.0f;
    };
    set(0, r3 + r0);  // left
    set(1, r3 - r0);  // right
    set(2, r3 + r1);  // bottom
    set(3, r3 - r1);  // top
    set(4, r3 + r2);  // near
    set(5, r3 - r2);  // far
    return out;
  }

  bool intersects(const Aabb& box) const {
    for (const Plane& plane : planes) {
      // Pick the box corner furthest along the plane normal.
      const Vec3 positive{plane.normal.x >= 0.0f ? box.maximum.x : box.minimum.x,
                          plane.normal.y >= 0.0f ? box.maximum.y : box.minimum.y,
                          plane.normal.z >= 0.0f ? box.maximum.z : box.minimum.z};
      if (plane.distanceTo(positive) < 0.0f) return false;
    }
    return true;
  }

  bool contains(const Vec3& point) const {
    for (const Plane& plane : planes) {
      if (plane.distanceTo(point) < 0.0f) return false;
    }
    return true;
  }
};

// Projects a world point to normalised device coordinates. Returns false when
// the point is behind the near plane, where the divide would flip the sign.
inline bool projectToNdc(const Mat4& viewProjection, const Vec3& world, Vec3& ndcOut) {
  const Vec4 clip = viewProjection * Vec4(world, 1.0f);
  if (clip.w <= kEpsilon) return false;
  ndcOut = Vec3{clip.x / clip.w, clip.y / clip.w, clip.z / clip.w};
  return true;
}

}  // namespace tsbe
