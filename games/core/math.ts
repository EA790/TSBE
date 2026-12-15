/** Small, allocation-light math shared by every system. */

export interface Vec2 {
  x: number;
  y: number;
}
export interface Vec3 {
  x: number;
  y: number;
  z: number;
}
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const v2 = (x = 0, y = 0): Vec2 => ({ x, y });
export const v3 = (x = 0, y = 0, z = 0): Vec3 => ({ x, y, z });

export const clamp = (value: number, min: number, max: number): number =>
  value < min ? min : value > max ? max : value;

export const clamp01 = (value: number): number => clamp(value, 0, 1);

export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

export const inverseLerp = (a: number, b: number, value: number): number =>
  a === b ? 0 : clamp01((value - a) / (b - a));

export const smoothstep = (t: number): number => {
  const x = clamp01(t);
  return x * x * (3 - 2 * x);
};

/** Moves `value` toward `target` by at most `step`. */
export function approach(value: number, target: number, step: number): number {
  if (value < target) return Math.min(target, value + step);
  return Math.max(target, value - step);
}

/** Wraps into [0, period). */
export function wrap(value: number, period: number): number {
  if (period <= 0) return 0;
  const r = value % period;
  return r < 0 ? r + period : r;
}

export const DEG = Math.PI / 180;
export const RAD = 180 / Math.PI;

export const add2 = (a: Vec2, b: Vec2): Vec2 => ({ x: a.x + b.x, y: a.y + b.y });
export const sub2 = (a: Vec2, b: Vec2): Vec2 => ({ x: a.x - b.x, y: a.y - b.y });
export const scale2 = (a: Vec2, s: number): Vec2 => ({ x: a.x * s, y: a.y * s });
export const dot2 = (a: Vec2, b: Vec2): number => a.x * b.x + a.y * b.y;
export const len2 = (a: Vec2): number => Math.hypot(a.x, a.y);
export const dist2 = (a: Vec2, b: Vec2): number => Math.hypot(a.x - b.x, a.y - b.y);

export function normalize2(a: Vec2): Vec2 {
  const l = len2(a);
  return l === 0 ? { x: 0, y: 0 } : { x: a.x / l, y: a.y / l };
}

export const add3 = (a: Vec3, b: Vec3): Vec3 => ({ x: a.x + b.x, y: a.y + b.y, z: a.z + b.z });
export const sub3 = (a: Vec3, b: Vec3): Vec3 => ({ x: a.x - b.x, y: a.y - b.y, z: a.z - b.z });
export const scale3 = (a: Vec3, s: number): Vec3 => ({ x: a.x * s, y: a.y * s, z: a.z * s });
export const dot3 = (a: Vec3, b: Vec3): number => a.x * b.x + a.y * b.y + a.z * b.z;
export const cross3 = (a: Vec3, b: Vec3): Vec3 => ({
  x: a.y * b.z - a.z * b.y,
  y: a.z * b.x - a.x * b.z,
  z: a.x * b.y - a.y * b.x,
});
export const len3 = (a: Vec3): number => Math.hypot(a.x, a.y, a.z);
export const dist3 = (a: Vec3, b: Vec3): number =>
  Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);

export function normalize3(a: Vec3): Vec3 {
  const l = len3(a);
  return l === 0 ? { x: 0, y: 0, z: 0 } : { x: a.x / l, y: a.y / l, z: a.z / l };
}

/** Component-wise interpolation of two colours or positions. */
export const mix3 = (a: Vec3, b: Vec3, t: number): Vec3 => ({
  x: lerp(a.x, b.x, t),
  y: lerp(a.y, b.y, t),
  z: lerp(a.z, b.z, t),
});

export const vec2 = (a: Vec2): Vec2 => ({ x: a.x, y: a.y });
export const vec3 = (a: Vec3): Vec3 => ({ x: a.x, y: a.y, z: a.z });

export interface Aabb {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const aabb = (x: number, y: number, w: number, h: number): Aabb => ({ x, y, w, h });

export function aabbOverlap(a: Aabb, b: Aabb): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

export function aabbContains(a: Aabb, px: number, py: number): boolean {
  return px >= a.x && px <= a.x + a.w && py >= a.y && py <= a.y + a.h;
}

/** Closest point on an AABB to a point; used by circle-vs-box collision. */
export function closestOnAabb(b: Aabb, px: number, py: number): Vec2 {
  return {
    x: clamp(px, b.x, b.x + b.w),
    y: clamp(py, b.y, b.y + b.h),
  };
}

export const aabbCenter = (b: Aabb): Vec2 => ({ x: b.x + b.w / 2, y: b.y + b.h / 2 });

export const aabbInset = (b: Aabb, by: number): Aabb => ({
  x: b.x + by,
  y: b.y + by,
  w: Math.max(0, b.w - by * 2),
  h: Math.max(0, b.h - by * 2),
});

export interface Circle {
  x: number;
  y: number;
  r: number;
}

export function circleOverlap(a: Circle, b: Circle): boolean {
  return Math.hypot(a.x - b.x, a.y - b.y) < a.r + b.r;
}

/** Signed distance from a point to a plane (positive in front). */
export function planeDistance(normal: Vec3, point: Vec3, planePoint: Vec3): number {
  return dot3(normal, sub3(point, planePoint));
}
