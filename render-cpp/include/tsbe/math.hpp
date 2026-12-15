#pragma once
// TSBE renderer math.
//
// Column-major 4x4 matrices, matching the layout WebGL2 expects, so a matrix
// computed here can be uploaded with glUniformMatrix4fv without transposing.
// Element (row r, column c) lives at m[c * 4 + r].
//
// Everything is float32: the renderer targets mobile GPUs (Mali-G57) where
// float64 would cost registers for no visible gain.

#include <cmath>
#include <cstdint>

namespace tsbe {

constexpr float kPi = 3.14159265358979323846f;
constexpr float kEpsilon = 1e-6f;

inline float radians(float degrees) { return degrees * (kPi / 180.0f); }
inline float degrees(float radians) { return radians * (180.0f / kPi); }

inline float clampf(float v, float lo, float hi) {
  return v < lo ? lo : (v > hi ? hi : v);
}

inline float lerpf(float a, float b, float t) { return a + (b - a) * t; }

inline float smoothstep(float edge0, float edge1, float x) {
  const float t = clampf((x - edge0) / (edge1 - edge0), 0.0f, 1.0f);
  return t * t * (3.0f - 2.0f * t);
}

struct Vec2 {
  float x = 0.0f;
  float y = 0.0f;

  Vec2() = default;
  Vec2(float x_, float y_) : x(x_), y(y_) {}

  Vec2 operator+(const Vec2& o) const { return {x + o.x, y + o.y}; }
  Vec2 operator-(const Vec2& o) const { return {x - o.x, y - o.y}; }
  Vec2 operator*(float s) const { return {x * s, y * s}; }
  Vec2 operator/(float s) const { return {x / s, y / s}; }
  Vec2& operator+=(const Vec2& o) { x += o.x; y += o.y; return *this; }
  Vec2& operator-=(const Vec2& o) { x -= o.x; y -= o.y; return *this; }
};

inline float dot(const Vec2& a, const Vec2& b) { return a.x * b.x + a.y * b.y; }
inline float length(const Vec2& v) { return std::sqrt(dot(v, v)); }
inline Vec2 normalize(const Vec2& v) {
  const float len = length(v);
  return len > kEpsilon ? v / len : Vec2{};
}

struct Vec3 {
  float x = 0.0f;
  float y = 0.0f;
  float z = 0.0f;

  Vec3() = default;
  Vec3(float x_, float y_, float z_) : x(x_), y(y_), z(z_) {}
  explicit Vec3(float s) : x(s), y(s), z(s) {}

  Vec3 operator+(const Vec3& o) const { return {x + o.x, y + o.y, z + o.z}; }
  Vec3 operator-(const Vec3& o) const { return {x - o.x, y - o.y, z - o.z}; }
  Vec3 operator-() const { return {-x, -y, -z}; }
  Vec3 operator*(float s) const { return {x * s, y * s, z * s}; }
  Vec3 operator*(const Vec3& o) const { return {x * o.x, y * o.y, z * o.z}; }
  // Componentwise divide, used by the Reinhard tone map (c / (c + white)).
  Vec3 operator/(const Vec3& o) const { return {x / o.x, y / o.y, z / o.z}; }
  Vec3 operator/(float s) const { return {x / s, y / s, z / s}; }
  Vec3& operator+=(const Vec3& o) { x += o.x; y += o.y; z += o.z; return *this; }
  Vec3& operator-=(const Vec3& o) { x -= o.x; y -= o.y; z -= o.z; return *this; }
  Vec3& operator*=(float s) { x *= s; y *= s; z *= s; return *this; }

  float operator[](int i) const { return i == 0 ? x : (i == 1 ? y : z); }
  float& operator[](int i) { return i == 0 ? x : (i == 1 ? y : z); }
};

inline float dot(const Vec3& a, const Vec3& b) { return a.x * b.x + a.y * b.y + a.z * b.z; }

inline Vec3 cross(const Vec3& a, const Vec3& b) {
  return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x};
}

inline float length(const Vec3& v) { return std::sqrt(dot(v, v)); }
inline float lengthSquared(const Vec3& v) { return dot(v, v); }

inline Vec3 normalize(const Vec3& v) {
  const float len = length(v);
  return len > kEpsilon ? v / len : Vec3{0.0f, 0.0f, 1.0f};
}

inline Vec3 lerp(const Vec3& a, const Vec3& b, float t) { return a + (b - a) * t; }

inline Vec3 reflect(const Vec3& incident, const Vec3& normal) {
  return incident - normal * (2.0f * dot(incident, normal));
}

inline Vec3 min(const Vec3& a, const Vec3& b) {
  return {a.x < b.x ? a.x : b.x, a.y < b.y ? a.y : b.y, a.z < b.z ? a.z : b.z};
}

inline Vec3 max(const Vec3& a, const Vec3& b) {
  return {a.x > b.x ? a.x : b.x, a.y > b.y ? a.y : b.y, a.z > b.z ? a.z : b.z};
}

struct Vec4 {
  float x = 0.0f;
  float y = 0.0f;
  float z = 0.0f;
  float w = 0.0f;

  Vec4() = default;
  Vec4(float x_, float y_, float z_, float w_) : x(x_), y(y_), z(z_), w(w_) {}
  Vec4(const Vec3& v, float w_) : x(v.x), y(v.y), z(v.z), w(w_) {}

  Vec4 operator+(const Vec4& o) const { return {x + o.x, y + o.y, z + o.z, w + o.w}; }
  Vec4 operator-(const Vec4& o) const { return {x - o.x, y - o.y, z - o.z, w - o.w}; }
  Vec4 operator*(float s) const { return {x * s, y * s, z * s, w * s}; }

  Vec3 xyz() const { return {x, y, z}; }
  float operator[](int i) const { return i == 0 ? x : (i == 1 ? y : (i == 2 ? z : w)); }
  float& operator[](int i) { return i == 0 ? x : (i == 1 ? y : (i == 2 ? z : w)); }
};

// Column-major 4x4. m[column * 4 + row].
struct Mat4 {
  float m[16] = {1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1};

  Mat4() = default;

  static Mat4 identity() { return Mat4{}; }

  static Mat4 zero() {
    Mat4 out;
    for (float& v : out.m) v = 0.0f;
    return out;
  }

  float& at(int row, int column) { return m[column * 4 + row]; }
  float at(int row, int column) const { return m[column * 4 + row]; }

  static Mat4 translation(const Vec3& t) {
    Mat4 out;
    out.at(0, 3) = t.x;
    out.at(1, 3) = t.y;
    out.at(2, 3) = t.z;
    return out;
  }

  static Mat4 scaling(const Vec3& s) {
    Mat4 out;
    out.at(0, 0) = s.x;
    out.at(1, 1) = s.y;
    out.at(2, 2) = s.z;
    return out;
  }

  static Mat4 rotationX(float angle) {
    Mat4 out;
    const float c = std::cos(angle);
    const float s = std::sin(angle);
    out.at(1, 1) = c; out.at(1, 2) = -s;
    out.at(2, 1) = s; out.at(2, 2) = c;
    return out;
  }

  static Mat4 rotationY(float angle) {
    Mat4 out;
    const float c = std::cos(angle);
    const float s = std::sin(angle);
    out.at(0, 0) = c; out.at(0, 2) = s;
    out.at(2, 0) = -s; out.at(2, 2) = c;
    return out;
  }

  static Mat4 rotationZ(float angle) {
    Mat4 out;
    const float c = std::cos(angle);
    const float s = std::sin(angle);
    out.at(0, 0) = c; out.at(0, 1) = -s;
    out.at(1, 0) = s; out.at(1, 1) = c;
    return out;
  }

  // Right-handed perspective mapping depth to [-1, 1], the OpenGL convention
  // that the WebGL2 viewport also uses.
  static Mat4 perspective(float fovYRadians, float aspect, float nearZ, float farZ) {
    Mat4 out = zero();
    const float f = 1.0f / std::tan(fovYRadians * 0.5f);
    out.at(0, 0) = f / (aspect > kEpsilon ? aspect : 1.0f);
    out.at(1, 1) = f;
    out.at(2, 2) = (farZ + nearZ) / (nearZ - farZ);
    out.at(2, 3) = (2.0f * farZ * nearZ) / (nearZ - farZ);
    out.at(3, 2) = -1.0f;
    return out;
  }

  static Mat4 orthographic(float left, float right, float bottom, float top,
                           float nearZ, float farZ) {
    Mat4 out = identity();
    out.at(0, 0) = 2.0f / (right - left);
    out.at(1, 1) = 2.0f / (top - bottom);
    out.at(2, 2) = -2.0f / (farZ - nearZ);
    out.at(0, 3) = -(right + left) / (right - left);
    out.at(1, 3) = -(top + bottom) / (top - bottom);
    out.at(2, 3) = -(farZ + nearZ) / (farZ - nearZ);
    return out;
  }

  static Mat4 lookAt(const Vec3& eye, const Vec3& center, const Vec3& up) {
    const Vec3 f = normalize(center - eye);
    const Vec3 s = normalize(cross(f, up));
    const Vec3 u = cross(s, f);
    Mat4 out = identity();
    out.at(0, 0) = s.x; out.at(0, 1) = s.y; out.at(0, 2) = s.z;
    out.at(1, 0) = u.x; out.at(1, 1) = u.y; out.at(1, 2) = u.z;
    out.at(2, 0) = -f.x; out.at(2, 1) = -f.y; out.at(2, 2) = -f.z;
    out.at(0, 3) = -dot(s, eye);
    out.at(1, 3) = -dot(u, eye);
    out.at(2, 3) = dot(f, eye);
    return out;
  }

  Mat4 operator*(const Mat4& rhs) const {
    Mat4 out = zero();
    for (int column = 0; column < 4; ++column) {
      for (int row = 0; row < 4; ++row) {
        float sum = 0.0f;
        for (int k = 0; k < 4; ++k) sum += at(row, k) * rhs.at(k, column);
        out.at(row, column) = sum;
      }
    }
    return out;
  }

  Vec4 operator*(const Vec4& v) const {
    return {at(0, 0) * v.x + at(0, 1) * v.y + at(0, 2) * v.z + at(0, 3) * v.w,
            at(1, 0) * v.x + at(1, 1) * v.y + at(1, 2) * v.z + at(1, 3) * v.w,
            at(2, 0) * v.x + at(2, 1) * v.y + at(2, 2) * v.z + at(2, 3) * v.w,
            at(3, 0) * v.x + at(3, 1) * v.y + at(3, 2) * v.z + at(3, 3) * v.w};
  }

  Vec3 transformPoint(const Vec3& p) const {
    const Vec4 out = (*this) * Vec4(p, 1.0f);
    return out.w > kEpsilon ? Vec3{out.x / out.w, out.y / out.w, out.z / out.w}
                            : Vec3{out.x, out.y, out.z};
  }

  Vec3 transformDirection(const Vec3& d) const {
    const Vec4 out = (*this) * Vec4(d, 0.0f);
    return {out.x, out.y, out.z};
  }

  // Upper-left 3x3 of the inverse transpose, as a mat4 for direct upload.
  // Used for normals under non-uniform scale.
  Mat4 normalMatrix() const {
    const float a = at(0, 0), b = at(0, 1), c = at(0, 2);
    const float d = at(1, 0), e = at(1, 1), f = at(1, 2);
    const float g = at(2, 0), h = at(2, 1), i = at(2, 2);
    const float det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    Mat4 out = identity();
    if (std::fabs(det) < 1e-9f) return out;
    const float inv = 1.0f / det;
    // Cofactor matrix / det is the inverse transpose of the 3x3 block.
    out.at(0, 0) = (e * i - f * h) * inv;
    out.at(1, 0) = -(b * i - c * h) * inv;
    out.at(2, 0) = (b * f - c * e) * inv;
    out.at(0, 1) = -(d * i - f * g) * inv;
    out.at(1, 1) = (a * i - c * g) * inv;
    out.at(2, 1) = -(a * f - c * d) * inv;
    out.at(0, 2) = (d * h - e * g) * inv;
    out.at(1, 2) = -(a * h - b * g) * inv;
    out.at(2, 2) = (a * e - b * d) * inv;
    return out;
  }

  bool nearlyEquals(const Mat4& o, float tolerance = 1e-4f) const {
    for (int i = 0; i < 16; ++i) {
      if (std::fabs(m[i] - o.m[i]) > tolerance) return false;
    }
    return true;
  }
};

struct Quat {
  float x = 0.0f;
  float y = 0.0f;
  float z = 0.0f;
  float w = 1.0f;

  Quat() = default;
  Quat(float x_, float y_, float z_, float w_) : x(x_), y(y_), z(z_), w(w_) {}

  static Quat identity() { return Quat{}; }

  static Quat fromAxisAngle(const Vec3& axis, float angle) {
    const Vec3 n = normalize(axis);
    const float half = angle * 0.5f;
    const float s = std::sin(half);
    return {n.x * s, n.y * s, n.z * s, std::cos(half)};
  }

  // Euler in degrees, applied Z then Y then X (yaw-pitch-roll), matching the
  // inspector fields in the studio.
  static Quat fromEulerDegrees(const Vec3& euler) {
    const Quat rz = fromAxisAngle({0, 0, 1}, radians(euler.z));
    const Quat ry = fromAxisAngle({0, 1, 0}, radians(euler.y));
    const Quat rx = fromAxisAngle({1, 0, 0}, radians(euler.x));
    return (rx * ry) * rz;
  }

  Quat operator*(const Quat& o) const {
    return {w * o.x + x * o.w + y * o.z - z * o.y,
            w * o.y - x * o.z + y * o.w + z * o.x,
            w * o.z + x * o.y - y * o.x + z * o.w,
            w * o.w - x * o.x - y * o.y - z * o.z};
  }

  Quat conjugate() const { return {-x, -y, -z, w}; }

  Vec3 rotate(const Vec3& v) const {
    const Vec3 u{x, y, z};
    const float s = w;
    return u * (2.0f * dot(u, v)) + v * (s * s - dot(u, u)) + cross(u, v) * (2.0f * s);
  }

  Mat4 toMat4() const {
    Mat4 out = Mat4::identity();
    const float xx = x * x, yy = y * y, zz = z * z;
    const float xy = x * y, xz = x * z, yz = y * z;
    const float wx = w * x, wy = w * y, wz = w * z;
    out.at(0, 0) = 1 - 2 * (yy + zz);
    out.at(0, 1) = 2 * (xy - wz);
    out.at(0, 2) = 2 * (xz + wy);
    out.at(1, 0) = 2 * (xy + wz);
    out.at(1, 1) = 1 - 2 * (xx + zz);
    out.at(1, 2) = 2 * (yz - wx);
    out.at(2, 0) = 2 * (xz - wy);
    out.at(2, 1) = 2 * (yz + wx);
    out.at(2, 2) = 1 - 2 * (xx + yy);
    return out;
  }
};

struct Ray {
  Vec3 origin;
  Vec3 direction;
};

// A ray/plane intersection used by picking and the gizmo.
inline bool intersectRayPlane(const Ray& ray, const Vec3& planePoint, const Vec3& planeNormal,
                              float& tOut) {
  const float denom = dot(ray.direction, planeNormal);
  if (std::fabs(denom) < kEpsilon) return false;
  const float t = dot(planePoint - ray.origin, planeNormal) / denom;
  if (t < 0.0f) return false;
  tOut = t;
  return true;
}

struct Aabb {
  Vec3 minimum{-1.0f, -1.0f, -1.0f};
  Vec3 maximum{1.0f, 1.0f, 1.0f};

  Vec3 center() const { return (minimum + maximum) * 0.5f; }
  Vec3 extent() const { return (maximum - minimum) * 0.5f; }

  Aabb transformed(const Mat4& m) const {
    Aabb out;
    out.minimum = Vec3{1e30f, 1e30f, 1e30f};
    out.maximum = Vec3{-1e30f, -1e30f, -1e30f};
    for (int corner = 0; corner < 8; ++corner) {
      const Vec3 p{(corner & 1) ? maximum.x : minimum.x,
                   (corner & 2) ? maximum.y : minimum.y,
                   (corner & 4) ? maximum.z : minimum.z};
      const Vec3 t = m.transformPoint(p);
      out.minimum = min(out.minimum, t);
      out.maximum = max(out.maximum, t);
    }
    return out;
  }

  bool intersects(const Aabb& o) const {
    return minimum.x <= o.maximum.x && maximum.x >= o.minimum.x &&
           minimum.y <= o.maximum.y && maximum.y >= o.minimum.y &&
           minimum.z <= o.maximum.z && maximum.z >= o.minimum.z;
  }
};

}  // namespace tsbe
