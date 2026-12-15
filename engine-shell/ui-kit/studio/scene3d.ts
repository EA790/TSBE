/**
 * The editor viewport: WebGL2, driven by the Rust scene.
 *
 * Geometry and transforms come from `studio_session.rs`; this file only moves
 * them onto the GPU. Orbit, pan and dolly are camera input, and a click in
 * sculpt mode ray-casts the selected mesh to find the surface point the brush
 * should hit — the dab itself happens in Rust.
 *
 * The grid is procedural (fwidth lines) so it stays one pixel wide at any
 * distance. Nothing here is a placeholder: if the core is absent the component
 * that owns this class does not mount it.
 */

export type WorldNode = {
  id: number;
  name: string;
  kind: string;
  t: [number, number, number];
  r: [number, number, number, number];
  s: [number, number, number];
  albedo: string;
  metallic: number;
  roughness: number;
  mesh: boolean;
};

export type WorldStats = {
  fps: number;
  frameMs: number;
  triangles: number;
  draws: number;
};

type Vec3 = [number, number, number];

const MESH_VERTEX = `#version 300 es
in vec3 aPosition;
in vec3 aNormal;
uniform mat4 uViewProjection;
uniform mat4 uModel;
uniform mat3 uNormalMatrix;
out vec3 vNormal;
out vec3 vWorld;
void main() {
  vec4 world = uModel * vec4(aPosition, 1.0);
  vWorld = world.xyz;
  vNormal = uNormalMatrix * aNormal;
  gl_Position = uViewProjection * world;
}`;

const MESH_FRAGMENT = `#version 300 es
precision highp float;
in vec3 vNormal;
in vec3 vWorld;
uniform vec3 uAlbedo;
uniform float uMetallic;
uniform float uRoughness;
uniform vec3 uEye;
uniform float uSelected;
out vec4 colour;
void main() {
  vec3 n = normalize(vNormal);
  vec3 lightDir = normalize(vec3(0.45, 0.82, 0.36));
  vec3 accent = vec3(0.29, 0.62, 1.0);
  float diffuse = max(dot(n, lightDir), 0.0);
  // Half-Lambert fill keeps the shadow side readable without a second light.
  float fill = (dot(n, normalize(vec3(-0.5, 0.3, -0.6))) * 0.5 + 0.5) * 0.35;
  vec3 view = normalize(uEye - vWorld);
  vec3 halfV = normalize(lightDir + view);
  float gloss = mix(48.0, 4.0, uRoughness);
  float spec = pow(max(dot(n, halfV), 0.0), gloss) * (1.0 - uRoughness) * (0.4 + uMetallic * 0.9);
  float fresnel = pow(1.0 - max(dot(n, view), 0.0), 3.0);
  vec3 base = uAlbedo;
  vec3 lit = base * (0.16 + diffuse * 0.92 + fill) + vec3(spec) + accent * fresnel * 0.05;
  // Selection reads as an inner glow along the silhouette, not an outline
  // pass, so it costs nothing extra and cannot z-fight.
  lit += accent * fresnel * uSelected * 0.9;
  vec3 mapped = lit / (lit + vec3(0.94));
  colour = vec4(pow(mapped, vec3(1.0 / 2.2)), 1.0);
}`;

const GRID_VERTEX = `#version 300 es
in vec2 aPlane;
uniform mat4 uViewProjection;
out vec3 vWorld;
void main() {
  vWorld = vec3(aPlane.x, 0.0, aPlane.y);
  gl_Position = uViewProjection * vec4(vWorld, 1.0);
}`;

const GRID_FRAGMENT = `#version 300 es
precision highp float;
in vec3 vWorld;
uniform vec3 uMinor;
uniform vec3 uMajor;
uniform vec3 uAxisX;
uniform vec3 uAxisZ;
out vec4 colour;
float line(float coord, float width) {
  float deriv = fwidth(coord);
  float value = abs(fract(coord - 0.5) - 0.5) / max(deriv, 1e-5);
  return 1.0 - min(value, 1.0) * width;
}
void main() {
  vec2 p = vWorld.xz;
  float minor = max(line(p.x, 1.0), line(p.y, 1.0));
  float major = max(line(p.x * 0.2, 1.0), line(p.y * 0.2, 1.0));
  float dist = length(p);
  float fade = 1.0 - smoothstep(9.0, 26.0, dist);
  vec3 base = mix(uMinor, uMajor, major);
  float axisX = 1.0 - min(abs(p.y) / max(fwidth(p.y), 1e-5), 1.0);
  float axisZ = 1.0 - min(abs(p.x) / max(fwidth(p.x), 1e-5), 1.0);
  base = mix(base, uAxisX, axisX * 0.9);
  base = mix(base, uAxisZ, axisZ * 0.9);
  float alpha = max(max(minor, major), max(axisX, axisZ)) * fade;
  if (alpha < 0.01) discard;
  colour = vec4(base, alpha * 0.9);
}`;

/* ------------------------------------------------------------------ maths */

const multiply4 = (a: Float32Array, b: Float32Array): Float32Array => {
  const out = new Float32Array(16);
  for (let col = 0; col < 4; col += 1) {
    for (let row = 0; row < 4; row += 1) {
      let sum = 0;
      for (let k = 0; k < 4; k += 1) sum += a[k * 4 + row]! * b[col * 4 + k]!;
      out[col * 4 + row] = sum;
    }
  }
  return out;
};

const perspective = (fov: number, aspect: number, near: number, far: number): Float32Array => {
  const f = 1 / Math.tan(fov / 2);
  const out = new Float32Array(16);
  out[0] = f / aspect;
  out[5] = f;
  out[10] = (far + near) / (near - far);
  out[11] = -1;
  out[14] = (2 * far * near) / (near - far);
  return out;
};

const normalise = (v: Vec3): Vec3 => {
  const length = Math.hypot(v[0], v[1], v[2]) || 1;
  return [v[0] / length, v[1] / length, v[2] / length];
};

const cross = (a: Vec3, b: Vec3): Vec3 => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
];

const lookAt = (eye: Vec3, target: Vec3, up: Vec3): Float32Array => {
  const z = normalise([eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]]);
  const x = normalise(cross(up, z));
  const y = cross(z, x);
  return new Float32Array([
    x[0], y[0], z[0], 0,
    x[1], y[1], z[1], 0,
    x[2], y[2], z[2], 0,
    -(x[0] * eye[0] + x[1] * eye[1] + x[2] * eye[2]),
    -(y[0] * eye[0] + y[1] * eye[1] + y[2] * eye[2]),
    -(z[0] * eye[0] + z[1] * eye[1] + z[2] * eye[2]),
    1,
  ]);
};

/** Translation * rotation * scale, column-major like GL expects. */
const compose = (t: Vec3, q: [number, number, number, number], s: Vec3): Float32Array => {
  const [x, y, z, w] = q;
  const x2 = x + x;
  const y2 = y + y;
  const z2 = z + z;
  const xx = x * x2;
  const xy = x * y2;
  const xz = x * z2;
  const yy = y * y2;
  const yz = y * z2;
  const zz = z * z2;
  const wx = w * x2;
  const wy = w * y2;
  const wz = w * z2;
  return new Float32Array([
    (1 - (yy + zz)) * s[0], (xy + wz) * s[0], (xz - wy) * s[0], 0,
    (xy - wz) * s[1], (1 - (xx + zz)) * s[1], (yz + wx) * s[1], 0,
    (xz + wy) * s[2], (yz - wx) * s[2], (1 - (xx + yy)) * s[2], 0,
    t[0], t[1], t[2], 1,
  ]);
};

const normalMatrix = (m: Float32Array): Float32Array => {
  // Inverse-transpose of the upper 3x3. The scale is uniform in practice, but
  // the inspector allows per-axis scale, so this is not a shortcut.
  const a = m[0]!, b = m[1]!, c = m[2]!;
  const d = m[4]!, e = m[5]!, f = m[6]!;
  const g = m[8]!, h = m[9]!, i = m[10]!;
  const det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
  if (Math.abs(det) < 1e-9) return new Float32Array([1, 0, 0, 0, 1, 0, 0, 0, 1]);
  const inv = 1 / det;
  return new Float32Array([
    (e * i - f * h) * inv, (c * h - b * i) * inv, (b * f - c * e) * inv,
    (f * g - d * i) * inv, (a * i - c * g) * inv, (c * d - a * f) * inv,
    (d * h - e * g) * inv, (b * g - a * h) * inv, (a * e - b * d) * inv,
  ]);
};

const hex = (text: string): Vec3 => {
  const value = text.replace('#', '');
  if (value.length !== 6) return [0.5, 0.5, 0.55];
  const channel = (at: number) => {
    const v = parseInt(value.slice(at, at + 2), 16) / 255;
    return Number.isFinite(v) ? v : 0.5;
  };
  return [channel(0) ** 2.2, channel(2) ** 2.2, channel(4) ** 2.2];
};

type Program = {
  program: WebGLProgram;
  uniforms: Record<string, WebGLUniformLocation | null>;
};

const build = (gl: WebGL2RenderingContext, vertex: string, fragment: string): Program | null => {
  const compile = (type: number, source: string) => {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      gl.deleteShader(shader);
      return null;
    }
    return shader;
  };
  const vs = compile(gl.VERTEX_SHADER, vertex);
  const fs = compile(gl.FRAGMENT_SHADER, fragment);
  if (!vs || !fs) return null;
  const program = gl.createProgram();
  if (!program) return null;
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
  const names = ['uViewProjection', 'uModel', 'uNormalMatrix', 'uAlbedo', 'uMetallic', 'uRoughness', 'uEye', 'uSelected', 'uMinor', 'uMajor', 'uAxisX', 'uAxisZ'];
  const uniforms: Record<string, WebGLUniformLocation | null> = {};
  for (const name of names) uniforms[name] = gl.getUniformLocation(program, name);
  return { program, uniforms };
};

type GpuMesh = {
  buffer: WebGLBuffer;
  indices: WebGLBuffer;
  count: number;
  triangles: number;
  positions: Float32Array<ArrayBufferLike>;
  indicesData: Uint32Array<ArrayBufferLike>;
};

export class Scene3D {
  readonly supported: boolean;
  /** Unmasked renderer string, when the driver exposes it. */
  renderer = '';
  failure = '';
  private gl: WebGL2RenderingContext | null = null;
  private meshProgram: Program | null = null;
  private gridProgram: Program | null = null;
  private gridBuffer: WebGLBuffer | null = null;
  private meshes = new Map<number, GpuMesh>();
  private nodes: WorldNode[] = [];
  private selected: number | null = null;
  private sculptTarget: number | null = null;
  private yaw = 0.72;
  private pitch = 0.38;
  private distance = 9.4;
  private target: Vec3 = [0, 1, 0];
  private autoOrbit = false;
  private raf = 0;
  private last = 0;
  private samples: number[] = [];
  private lastReport = 0;
  private dragging: 'orbit' | 'pan' | null = null;
  private pointer = new Map<number, { x: number; y: number }>();
  private pinch = 0;
  private pinchCenter: { x: number; y: number } | null = null;
  private observer: ResizeObserver | null = null;
  private camera: Float32Array<ArrayBufferLike> = new Float32Array(16);
  readonly onStats?: (stats: WorldStats) => void;
  /** World-space point under the cursor, in sculpt mode. */
  onDab?: (point: Vec3, invert: boolean) => void;
  /** Called with a node id when a click hits a mesh in select mode. */
  onPick?: (id: number | null) => void;

  constructor(
    private canvas: HTMLCanvasElement,
    options: { onStats?: (stats: WorldStats) => void } = {},
  ) {
    this.onStats = options.onStats;
    const gl = canvas.getContext('webgl2', { antialias: true, alpha: true, powerPreference: 'high-performance' });
    this.supported = Boolean(gl);
    if (!gl) {
      this.failure = 'this browser did not create a WebGL2 context';
      return;
    }
    this.gl = gl;
    const debug = gl.getExtension('WEBGL_debug_renderer_info');
    if (debug) {
      this.renderer = String(gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) ?? '');
    }
    this.meshProgram = build(gl, MESH_VERTEX, MESH_FRAGMENT);
    this.gridProgram = build(gl, GRID_VERTEX, GRID_FRAGMENT);
    if (!this.meshProgram || !this.gridProgram) {
      this.supported = false;
      this.failure = 'the viewport shaders did not compile';
      gl.deleteProgram(this.meshProgram?.program ?? null);
      gl.deleteProgram(this.gridProgram?.program ?? null);
      return;
    }
    const plane = gl.createBuffer();
    this.gridBuffer = plane;
    gl.bindBuffer(gl.ARRAY_BUFFER, plane);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-30, -30, 30, 30, 30, -30, -30, -30, -30, 30, 30, 30]), gl.STATIC_DRAW);
    this.attach();
    this.observer = new ResizeObserver(() => this.resize());
    this.observer.observe(canvas);
    this.resize();
    this.last = performance.now();
    const loop = (now: number) => {
      this.raf = requestAnimationFrame(loop);
      if (document.hidden) {
        this.last = now;
        return;
      }
      this.draw(now);
    };
    this.raf = requestAnimationFrame(loop);
  }

  setScene(nodes: WorldNode[], selected: number | null, sculptTarget: number | null): void {
    this.nodes = nodes;
    this.selected = selected;
    this.sculptTarget = sculptTarget;
  }

  setMesh(id: number, positions: Float32Array<ArrayBufferLike>, normals: Float32Array<ArrayBufferLike>, indices: Uint32Array<ArrayBufferLike>): void {
    const gl = this.gl;
    if (!gl) return;
    const count = positions.length / 3;
    const data = new Float32Array(count * 6);
    for (let i = 0; i < count; i += 1) {
      data[i * 6] = positions[i * 3]!;
      data[i * 6 + 1] = positions[i * 3 + 1]!;
      data[i * 6 + 2] = positions[i * 3 + 2]!;
      data[i * 6 + 3] = normals[i * 3]!;
      data[i * 6 + 4] = normals[i * 3 + 1]!;
      data[i * 6 + 5] = normals[i * 3 + 2]!;
    }
    const existing = this.meshes.get(id);
    if (existing) {
      gl.bindBuffer(gl.ARRAY_BUFFER, existing.buffer);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, existing.indices);
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.DYNAMIC_DRAW);
      existing.count = indices.length;
      existing.triangles = indices.length / 3;
      existing.positions = positions;
      existing.indicesData = indices;
      return;
    }
    const buffer = gl.createBuffer();
    const indexBuffer = gl.createBuffer();
    if (!buffer || !indexBuffer) return;
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indexBuffer);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.DYNAMIC_DRAW);
    this.meshes.set(id, { buffer, indices: indexBuffer, count: indices.length, triangles: indices.length / 3, positions, indicesData: indices });
  }

  /** Preview mode: a slow turntable instead of a still frame. */
  setAutoOrbit(on: boolean): void {
    this.autoOrbit = on;
  }

  /** Reset the framing. Used by the viewport's home button and double-click. */
  resetCamera(): void {
    this.yaw = 0.72;
    this.pitch = 0.38;
    this.distance = 9.4;
    this.target = [0, 1, 0];
  }

  private resize(): void {
    const gl = this.gl;
    if (!gl) return;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    const width = Math.max(1, Math.round(this.canvas.clientWidth * ratio));
    const height = Math.max(1, Math.round(this.canvas.clientHeight * ratio));
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
    }
  }

  private eye(): Vec3 {
    return [
      this.target[0] + this.distance * Math.cos(this.pitch) * Math.sin(this.yaw),
      this.target[1] + this.distance * Math.sin(this.pitch),
      this.target[2] + this.distance * Math.cos(this.pitch) * Math.cos(this.yaw),
    ];
  }

  private attach(): void {
    const canvas = this.canvas;
    canvas.addEventListener('contextmenu', (event) => event.preventDefault());
    canvas.addEventListener('pointerdown', (event) => {
      // Middle-drag pans, so a trackpad or a three-button mouse never has to
      // borrow the right button.
      if (event.button === 1) event.preventDefault();
      this.pointer.set(event.pointerId, { x: event.clientX, y: event.clientY });
      canvas.setPointerCapture(event.pointerId);
      if (this.pointer.size === 2) {
        const [a, b] = [...this.pointer.values()];
        if (a && b) {
          this.pinch = Math.hypot(a.x - b.x, a.y - b.y);
          this.pinchCenter = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
        }
        return;
      }
      const sculpting = this.sculptTarget !== null;
      if (sculpting && event.button === 0) {
        this.dab(event);
        return;
      }
      this.dragging = event.button === 2 || event.button === 1 || event.shiftKey ? 'pan' : 'orbit';
    });
    canvas.addEventListener('pointermove', (event) => {
      const previous = this.pointer.get(event.pointerId);
      if (!previous) return;
      const dx = event.clientX - previous.x;
      const dy = event.clientY - previous.y;
      this.pointer.set(event.pointerId, { x: event.clientX, y: event.clientY });
      if (this.pointer.size === 2) {
        const [a, b] = [...this.pointer.values()];
        if (a && b) {
          const spacing = Math.hypot(a.x - b.x, a.y - b.y);
          if (this.pinch > 0) this.dolly(this.pinch / Math.max(spacing, 1));
          // Two fingers also pan: the midpoint is the handle.
          const center = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
          if (this.pinchCenter) this.panBy(center.x - this.pinchCenter.x, center.y - this.pinchCenter.y);
          this.pinch = spacing;
          this.pinchCenter = center;
        }
        return;
      }
      if (this.sculptTarget !== null && (event.buttons & 1) !== 0) {
        this.dab(event);
        return;
      }
      if (!this.dragging) return;
      if (this.dragging === 'orbit') {
        this.yaw -= dx * 0.008;
        this.pitch = Math.min(1.45, Math.max(-0.1, this.pitch + dy * 0.006));
        return;
      }
      this.panBy(dx, dy);
    });
    const release = (event: PointerEvent) => {
      this.pointer.delete(event.pointerId);
      if (this.pointer.size === 0) this.dragging = null;
      this.pinch = 0;
      this.pinchCenter = null;
    };
    canvas.addEventListener('pointerup', (event) => {
      if (this.sculptTarget === null && event.button === 0 && !this.dragging) this.pick(event);
      release(event);
    });
    canvas.addEventListener('pointercancel', release);
    canvas.addEventListener(
      'wheel',
      (event) => {
        event.preventDefault();
        this.dolly(Math.exp(event.deltaY * 0.0012));
      },
      { passive: false },
    );
    canvas.addEventListener('dblclick', () => this.resetCamera());
  }

  private dolly(factor: number): void {
    this.distance = Math.min(40, Math.max(0.9, this.distance * factor));
  }

  /** Pan moves the target in the camera's screen plane. */
  private panBy(dx: number, dy: number): void {
    if (dx === 0 && dy === 0) return;
    const scale = this.distance * 0.0016;
    const right: Vec3 = [Math.cos(this.yaw), 0, -Math.sin(this.yaw)];
    this.target = [
      this.target[0] - right[0] * dx * scale,
      this.target[1] + dy * scale,
      this.target[2] - right[2] * dx * scale,
    ];
  }

  private ray(event: PointerEvent): { origin: Vec3; direction: Vec3 } | null {
    const view = lookAt(this.eye(), this.target, [0, 1, 0]);
    const projection = perspective(0.8, this.canvas.clientWidth / Math.max(1, this.canvas.clientHeight), 0.05, 120);
    const inverse = new Float32Array(16);
    // Invert view-projection by solving the standard perspective inverse
    // analytically, then undoing the view rotation/translation.
    const vp = multiply4(projection, view);
    const m = vp;
    const a00 = m[0]!, a01 = m[1]!, a02 = m[2]!, a03 = m[3]!;
    const a10 = m[4]!, a11 = m[5]!, a12 = m[6]!, a13 = m[7]!;
    const a20 = m[8]!, a21 = m[9]!, a22 = m[10]!, a23 = m[11]!;
    const a30 = m[12]!, a31 = m[13]!, a32 = m[14]!, a33 = m[15]!;
    const b00 = a00 * a11 - a01 * a10;
    const b01 = a00 * a12 - a02 * a10;
    const b02 = a00 * a13 - a03 * a10;
    const b03 = a01 * a12 - a02 * a11;
    const b04 = a01 * a13 - a03 * a11;
    const b05 = a02 * a13 - a03 * a12;
    const b06 = a20 * a31 - a21 * a30;
    const b07 = a20 * a32 - a22 * a30;
    const b08 = a20 * a33 - a23 * a30;
    const b09 = a21 * a32 - a22 * a31;
    const b10 = a21 * a33 - a23 * a31;
    const b11 = a22 * a33 - a23 * a32;
    const det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
    if (Math.abs(det) < 1e-9) return null;
    const inv = 1 / det;
    inverse[0] = (a11 * b11 - a12 * b10 + a13 * b09) * inv;
    inverse[1] = (a02 * b10 - a01 * b11 - a03 * b09) * inv;
    inverse[2] = (a31 * b05 - a32 * b04 + a33 * b03) * inv;
    inverse[3] = (a22 * b04 - a21 * b05 - a23 * b03) * inv;
    inverse[4] = (a12 * b08 - a10 * b11 - a13 * b07) * inv;
    inverse[5] = (a00 * b11 - a02 * b08 + a03 * b07) * inv;
    inverse[6] = (a32 * b02 - a30 * b05 - a33 * b01) * inv;
    inverse[7] = (a20 * b05 - a22 * b02 + a23 * b01) * inv;
    inverse[8] = (a10 * b10 - a11 * b08 + a13 * b06) * inv;
    inverse[9] = (a01 * b08 - a00 * b10 - a03 * b06) * inv;
    inverse[10] = (a30 * b04 - a31 * b02 + a33 * b00) * inv;
    inverse[11] = (a21 * b02 - a20 * b04 - a23 * b00) * inv;
    inverse[12] = (a11 * b07 - a10 * b09 - a12 * b06) * inv;
    inverse[13] = (a00 * b09 - a01 * b07 + a02 * b06) * inv;
    inverse[14] = (a31 * b01 - a30 * b03 - a32 * b00) * inv;
    inverse[15] = (a20 * b03 - a21 * b01 + a22 * b00) * inv;

    const rect = this.canvas.getBoundingClientRect();
    const ndcX = ((event.clientX - rect.left) / rect.width) * 2 - 1;
    const ndcY = 1 - ((event.clientY - rect.top) / rect.height) * 2;
    const transform = (x: number, y: number, z: number): Vec3 => {
      const w = inverse[3]! * x + inverse[7]! * y + inverse[11]! * z + inverse[15]!;
      return [
        (inverse[0]! * x + inverse[4]! * y + inverse[8]! * z + inverse[12]!) / w,
        (inverse[1]! * x + inverse[5]! * y + inverse[9]! * z + inverse[13]!) / w,
        (inverse[2]! * x + inverse[6]! * y + inverse[10]! * z + inverse[14]!) / w,
      ];
    };
    const from = transform(ndcX, ndcY, -1);
    const to = transform(ndcX, ndcY, 1);
    return { origin: from, direction: normalise([to[0] - from[0], to[1] - from[1], to[2] - from[2]]) };
  }

  /** Nearest triangle hit on a node, in world space. */
  private hit(node: WorldNode, ray: { origin: Vec3; direction: Vec3 }): { point: Vec3; distance: number } | null {
    const gpu = this.meshes.get(node.id);
    if (!gpu) return null;
    const model = compose(node.t, node.r, node.s);
    const data = gpu.positions;
    const indices = gpu.indicesData;
    const o = ray.origin;
    const d = ray.direction;
    let best: { point: Vec3; distance: number } | null = null;
    for (let i = 0; i < indices.length; i += 3) {
      const points: Vec3[] = [];
      for (let k = 0; k < 3; k += 1) {
        const v = indices[i + k]! * 3;
        const x = data[v]!;
        const y = data[v + 1]!;
        const z = data[v + 2]!;
        points.push([
          model[0]! * x + model[4]! * y + model[8]! * z + model[12]!,
          model[1]! * x + model[5]! * y + model[9]! * z + model[13]!,
          model[2]! * x + model[6]! * y + model[10]! * z + model[14]!,
        ]);
      }
      const [p0, p1, p2] = points as [Vec3, Vec3, Vec3];
      const e1: Vec3 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
      const e2: Vec3 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
      const h = cross(d, e2);
      const a = e1[0] * h[0] + e1[1] * h[1] + e1[2] * h[2];
      if (Math.abs(a) < 1e-8) continue;
      const f = 1 / a;
      const s: Vec3 = [o[0] - p0[0], o[1] - p0[1], o[2] - p0[2]];
      const u = f * (s[0] * h[0] + s[1] * h[1] + s[2] * h[2]);
      if (u < 0 || u > 1) continue;
      const q = cross(s, e1);
      const v = f * (d[0] * q[0] + d[1] * q[1] + d[2] * q[2]);
      if (v < 0 || u + v > 1) continue;
      const t = f * (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]);
      if (t <= 0.001) continue;
      if (!best || t < best.distance) {
        best = {
          point: [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t],
          distance: t,
        };
      }
    }
    return best;
  }

  private dab(event: PointerEvent): void {
    if (this.sculptTarget === null || !this.onDab) return;
    const node = this.nodes.find((n) => n.id === this.sculptTarget);
    const ray = this.ray(event);
    if (!node || !ray) return;
    const found = this.hit(node, ray);
    if (!found) return;
    this.onDab(found.point, event.button === 2 || event.shiftKey);
  }

  private pick(event: PointerEvent): void {
    const ray = this.ray(event);
    if (!ray) return;
    let best: { id: number; distance: number } | null = null;
    for (const node of this.nodes) {
      if (!node.mesh) continue;
      const found = this.hit(node, ray);
      if (found && (!best || found.distance < best.distance)) best = { id: node.id, distance: found.distance };
    }
    this.onPick?.(best ? best.id : null);
  }

  private draw(now: number): void {
    const gl = this.gl;
    if (!gl || !this.meshProgram || !this.gridProgram) return;
    const delta = now - this.last;
    this.last = now;
    if (delta > 0) {
      this.samples.push(Math.min(delta, 100));
      if (this.samples.length > 90) this.samples.shift();
    }
    this.resize();
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.CULL_FACE);
    gl.cullFace(gl.BACK);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

    if (this.autoOrbit) this.yaw += 0.004;
    const eye = this.eye();
    const view = lookAt(eye, this.target, [0, 1, 0]);
    const projection = perspective(0.8, this.canvas.clientWidth / Math.max(1, this.canvas.clientHeight), 0.05, 120);
    this.camera = multiply4(projection, view);

    // Grid.
    const grid = this.gridProgram;
    gl.useProgram(grid.program);
    gl.uniformMatrix4fv(grid.uniforms.uViewProjection!, false, this.camera);
    gl.uniform3f(grid.uniforms.uMinor!, 0.15, 0.15, 0.16);
    gl.uniform3f(grid.uniforms.uMajor!, 0.24, 0.24, 0.26);
    gl.uniform3f(grid.uniforms.uAxisX!, 0.52, 0.3, 0.3);
    gl.uniform3f(grid.uniforms.uAxisZ!, 0.28, 0.42, 0.62);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.gridBuffer);
    const planeAt = gl.getAttribLocation(grid.program, 'aPlane');
    gl.enableVertexAttribArray(planeAt);
    gl.vertexAttribPointer(planeAt, 2, gl.FLOAT, false, 0, 0);
    gl.depthMask(false);
    gl.drawArrays(gl.TRIANGLES, 0, 6);
    gl.depthMask(true);

    // Meshes.
    const mesh = this.meshProgram;
    gl.useProgram(mesh.program);
    gl.uniformMatrix4fv(mesh.uniforms.uViewProjection!, false, this.camera);
    gl.uniform3fv(mesh.uniforms.uEye!, new Float32Array(eye));
    const positionAt = gl.getAttribLocation(mesh.program, 'aPosition');
    const normalAt = gl.getAttribLocation(mesh.program, 'aNormal');
    let triangles = 0;
    let draws = 0;
    for (const node of this.nodes) {
      const gpu = this.meshes.get(node.id);
      if (!gpu || !node.mesh) continue;
      const model = compose(node.t, node.r, node.s);
      gl.uniformMatrix4fv(mesh.uniforms.uModel!, false, model);
      gl.uniformMatrix3fv(mesh.uniforms.uNormalMatrix!, false, normalMatrix(model));
      const albedo = hex(node.albedo);
      gl.uniform3f(mesh.uniforms.uAlbedo!, albedo[0], albedo[1], albedo[2]);
      gl.uniform1f(mesh.uniforms.uMetallic!, node.metallic);
      gl.uniform1f(mesh.uniforms.uRoughness!, node.roughness);
      gl.uniform1f(mesh.uniforms.uSelected!, node.id === this.selected ? 1 : 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, gpu.buffer);
      gl.enableVertexAttribArray(positionAt);
      gl.vertexAttribPointer(positionAt, 3, gl.FLOAT, false, 24, 0);
      gl.enableVertexAttribArray(normalAt);
      gl.vertexAttribPointer(normalAt, 3, gl.FLOAT, false, 24, 12);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gpu.indices);
      gl.drawElements(gl.TRIANGLES, gpu.count, gl.UNSIGNED_INT, 0);
      triangles += gpu.triangles;
      draws += 1;
    }

    if (now - this.lastReport > 400) {
      this.lastReport = now;
      const ordered = [...this.samples].sort((a, b) => a - b);
      const middle = ordered.length >> 1;
      const frame =
        ordered.length === 0
          ? 0
          : ordered.length % 2 === 1
            ? ordered[middle]!
            : (ordered[middle - 1]! + ordered[middle]!) / 2;
      this.onStats?.({
        fps: frame > 0 ? Math.min(360, Math.round(1000 / frame)) : 0,
        frameMs: Number(frame.toFixed(2)),
        triangles,
        draws,
      });
    }
  }

  dispose(): void {
    cancelAnimationFrame(this.raf);
    this.observer?.disconnect();
    const gl = this.gl;
    if (!gl) return;
    for (const gpu of this.meshes.values()) {
      gl.deleteBuffer(gpu.buffer);
      gl.deleteBuffer(gpu.indices);
    }
    this.meshes.clear();
    if (this.gridBuffer) gl.deleteBuffer(this.gridBuffer);
    if (this.meshProgram) gl.deleteProgram(this.meshProgram.program);
    if (this.gridProgram) gl.deleteProgram(this.gridProgram.program);
    // Not WEBGL_lose_context: StrictMode remounts reuse the canvas context.
    this.gl = null;
  }
}
