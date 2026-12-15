/**
 * The Studio viewport.
 *
 * Raw WebGL2, no scene library: one mesh program with a directional light and a
 * rim term, and one procedural grid program. The scene stands in for the
 * outliner's Courtyard — a platform, four pillars, a carved sphere — because the
 * point is a live surface driven by the GPU, not a picture of one.
 *
 * Interaction is what an editor needs and nothing more: drag to orbit, wheel or
 * pinch to dolly, double-click to reset. Rendering stops when the tab is hidden.
 * The stats callback reports the measured frame time, so the panel can show what
 * the context is actually doing rather than a fixed number.
 */

export type ViewportStats = {
  fps: number;
  frameMs: number;
  triangles: number;
  draws: number;
};

type Vec3 = [number, number, number];

const MESH_VERTEX = `#version 300 es
in vec3 aPosition;
in vec3 aNormal;
in vec3 aColour;
uniform mat4 uViewProjection;
uniform mat4 uModel;
out vec3 vNormal;
out vec3 vColour;
out vec3 vWorld;
void main() {
  vec4 world = uModel * vec4(aPosition, 1.0);
  vWorld = world.xyz;
  vNormal = aNormal;
  vColour = aColour;
  gl_Position = uViewProjection * world;
}`;

const MESH_FRAGMENT = `#version 300 es
precision highp float;
in vec3 vNormal;
in vec3 vColour;
in vec3 vWorld;
uniform vec3 uLight;
uniform vec3 uEye;
uniform vec3 uTint;
uniform float uEmissive;
out vec4 colour;
void main() {
  vec3 n = normalize(vNormal);
  float diffuse = max(dot(n, normalize(uLight)), 0.0);
  // A cool bounce from below keeps the shadow side readable.
  float bounce = max(dot(n, vec3(0.0, -1.0, 0.0)), 0.0) * 0.18;
  vec3 view = normalize(uEye - vWorld);
  float rim = pow(1.0 - max(dot(n, view), 0.0), 2.5) * 0.35;
  vec3 base = vColour * uTint;
  vec3 lit = base * (0.22 + diffuse * 0.95 + bounce) + vec3(rim) * 0.5 + base * uEmissive;
  // Gamma, then a gentle shoulder so highlights do not clip to flat white.
  vec3 mapped = lit / (lit + vec3(0.92));
  colour = vec4(pow(mapped, vec3(1.0 / 2.2)), 1.0);
}`;

const GRID_VERTEX = `#version 300 es
in vec3 aPosition;
uniform mat4 uViewProjection;
out vec3 vWorld;
void main() {
  vWorld = aPosition;
  gl_Position = uViewProjection * vec4(aPosition, 1.0);
}`;

const GRID_FRAGMENT = `#version 300 es
precision highp float;
in vec3 vWorld;
uniform vec3 uLine;
uniform vec3 uAxis;
out vec4 colour;
void main() {
  vec2 coord = vWorld.xz;
  vec2 width = fwidth(coord);
  vec2 cell = abs(fract(coord - 0.5) - 0.5) / max(width, vec2(1e-5));
  float line = 1.0 - min(min(cell.x, cell.y), 1.0);
  // Every fifth line is the major division.
  vec2 majorCell = abs(fract(coord / 5.0 - 0.5) - 0.5) / max(width / 5.0, vec2(1e-5));
  float major = 1.0 - min(min(majorCell.x, majorCell.y), 1.0);
  float fade = 1.0 - smoothstep(7.0, 22.0, length(coord));
  float axis = 1.0 - smoothstep(0.0, 0.04, min(abs(coord.x), abs(coord.y)));
  vec3 tint = mix(uLine, uAxis, axis);
  float alpha = max(line * 0.42, major * 0.85) + axis * 0.6;
  colour = vec4(tint, clamp(alpha * fade, 0.0, 1.0));
}`;

/* ------------------------------------------------------------------ maths */

const identity4 = (): Float32Array => {
  const out = new Float32Array(16);
  out[0] = 1;
  out[5] = 1;
  out[10] = 1;
  out[15] = 1;
  return out;
};

const multiply4 = (a: Float32Array, b: Float32Array): Float32Array => {
  const out = new Float32Array(16);
  for (let column = 0; column < 4; column += 1) {
    for (let row = 0; row < 4; row += 1) {
      let sum = 0;
      for (let k = 0; k < 4; k += 1) sum += (a[k * 4 + row] ?? 0) * (b[column * 4 + k] ?? 0);
      out[column * 4 + row] = sum;
    }
  }
  return out;
};

const perspective = (fovY: number, aspect: number, near: number, far: number): Float32Array => {
  const out = new Float32Array(16);
  const f = 1 / Math.tan(fovY / 2);
  out[0] = f / Math.max(aspect, 1e-4);
  out[5] = f;
  out[10] = (far + near) / (near - far);
  out[11] = -1;
  out[14] = (2 * far * near) / (near - far);
  return out;
};

const lookAt = (eye: Vec3, target: Vec3, up: Vec3): Float32Array => {
  const sub = (a: Vec3, b: Vec3): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  const cross = (a: Vec3, b: Vec3): Vec3 => [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
  const normalise = (a: Vec3): Vec3 => {
    const length = Math.hypot(a[0], a[1], a[2]) || 1;
    return [a[0] / length, a[1] / length, a[2] / length];
  };
  const forward = normalise(sub(target, eye));
  const side = normalise(cross(forward, up));
  const trueUp = cross(side, forward);
  const out = new Float32Array(16);
  out[0] = side[0];
  out[1] = trueUp[0];
  out[2] = -forward[0];
  out[4] = side[1];
  out[5] = trueUp[1];
  out[6] = -forward[1];
  out[8] = side[2];
  out[9] = trueUp[2];
  out[10] = -forward[2];
  out[12] = -(side[0] * eye[0] + side[1] * eye[1] + side[2] * eye[2]);
  out[13] = -(trueUp[0] * eye[0] + trueUp[1] * eye[1] + trueUp[2] * eye[2]);
  out[14] = forward[0] * eye[0] + forward[1] * eye[1] + forward[2] * eye[2];
  out[15] = 1;
  return out;
};

const translation = (x: number, y: number, z: number, scale = 1): Float32Array => {
  const out = identity4();
  out[0] = scale;
  out[5] = scale;
  out[10] = scale;
  out[12] = x;
  out[13] = y;
  out[14] = z;
  return out;
};

/* --------------------------------------------------------------- geometry */

const hex = (value: string): Vec3 => {
  const text = value.trim().replace('#', '');
  const full = text.length === 3 ? text.split('').map((c) => c + c).join('') : text.padEnd(6, '0');
  const number = Number.parseInt(full.slice(0, 6), 16);
  if (!Number.isFinite(number)) return [0.6, 0.58, 0.54];
  return [((number >> 16) & 255) / 255, ((number >> 8) & 255) / 255, (number & 255) / 255];
};

class MeshBuilder {
  private data: number[] = [];

  triangle(a: Vec3, b: Vec3, c: Vec3, colour: Vec3): void {
    const u: Vec3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    const v: Vec3 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let normal: Vec3 = [
      u[1] * v[2] - u[2] * v[1],
      u[2] * v[0] - u[0] * v[2],
      u[0] * v[1] - u[1] * v[0],
    ];
    const length = Math.hypot(normal[0], normal[1], normal[2]) || 1;
    normal = [normal[0] / length, normal[1] / length, normal[2] / length];
    for (const point of [a, b, c]) {
      this.data.push(point[0], point[1], point[2], normal[0], normal[1], normal[2], colour[0], colour[1], colour[2]);
    }
  }

  quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3, colour: Vec3): void {
    this.triangle(a, b, c, colour);
    this.triangle(a, c, d, colour);
  }

  box(centre: Vec3, size: Vec3, colour: Vec3): void {
    const [cx, cy, cz] = centre;
    const [sx, sy, sz] = [size[0] / 2, size[1] / 2, size[2] / 2];
    const p = (x: number, y: number, z: number): Vec3 => [cx + x * sx, cy + y * sy, cz + z * sz];
    // +z, -z, +x, -x, +y, -y
    this.quad(p(-1, -1, 1), p(1, -1, 1), p(1, 1, 1), p(-1, 1, 1), colour);
    this.quad(p(1, -1, -1), p(-1, -1, -1), p(-1, 1, -1), p(1, 1, -1), colour);
    this.quad(p(1, -1, 1), p(1, -1, -1), p(1, 1, -1), p(1, 1, 1), colour);
    this.quad(p(-1, -1, -1), p(-1, -1, 1), p(-1, 1, 1), p(-1, 1, -1), colour);
    this.quad(p(-1, 1, 1), p(1, 1, 1), p(1, 1, -1), p(-1, 1, -1), colour);
    this.quad(p(-1, -1, -1), p(1, -1, -1), p(1, -1, 1), p(-1, -1, 1), colour);
  }

  /** Icosphere: 20 base faces subdivided `detail` times, then scaled. */
  sphere(centre: Vec3, radius: number, detail: number, colour: Vec3): void {
    const t = (1 + Math.sqrt(5)) / 2;
    // Twelve icosahedron vertices. In this set every edge is exactly 2 long, so
    // the faces can be derived instead of typed: any three vertices that are all
    // two apart form one of the twenty faces. Hand-written index tables are easy
    // to get subtly wrong, and a wrong face shows up as a spike through the mesh.
    const raw: Vec3[] = [
      [-1, t, 0], [1, t, 0], [-1, -t, 0], [1, -t, 0],
      [0, -1, t], [0, 1, t], [0, -1, -t], [0, 1, -t],
      [t, 0, -1], [t, 0, 1], [-t, 0, -1], [-t, 0, 1],
    ];
    // The raw vertices sit at radius 1.9 while subdivided midpoints sit at 1.0.
    // Normalising up front is what makes the surface a sphere instead of a ball
    // with twelve needles.
    const unit = (p: Vec3): Vec3 => {
      const length = Math.hypot(p[0], p[1], p[2]) || 1;
      return [p[0] / length, p[1] / length, p[2] / length];
    };
    const distance = (a: Vec3, b: Vec3) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    type Face = [Vec3, Vec3, Vec3];
    const facesInit: Face[] = [];
    for (let i = 0; i < raw.length; i += 1) {
      for (let j = i + 1; j < raw.length; j += 1) {
        for (let k = j + 1; k < raw.length; k += 1) {
          const a = raw[i]!;
          const b = raw[j]!;
          const c = raw[k]!;
          if (Math.abs(distance(a, b) - 2) < 1e-6 && Math.abs(distance(b, c) - 2) < 1e-6 && Math.abs(distance(c, a) - 2) < 1e-6) {
            facesInit.push([unit(a), unit(b), unit(c)]);
          }
        }
      }
    }
    if (facesInit.length !== 20) throw new Error(`icosahedron has ${facesInit.length} faces, expected 20`);
    // Winding is not implied by the vertex set: make every face wind outward, or
    // backface culling removes half the sphere and it looks peeled.
    let faces: Face[] = facesInit.map(([a, b, c]) => {
      const u: Vec3 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
      const v: Vec3 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
      const n: Vec3 = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
      const centroid: Vec3 = [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]];
      const outward = n[0] * centroid[0] + n[1] * centroid[1] + n[2] * centroid[2];
      return (outward >= 0 ? [a, b, c] : [a, c, b]) as Face;
    });
    const normalise = (p: Vec3): Vec3 => {
      const length = Math.hypot(p[0], p[1], p[2]) || 1;
      return [p[0] / length, p[1] / length, p[2] / length];
    };

    for (let level = 0; level < detail; level += 1) {
      const next: Face[] = [];
      for (const [a, b, c] of faces) {
        const ab = normalise([(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, (a[2] + b[2]) / 2]);
        const bc = normalise([(b[0] + c[0]) / 2, (b[1] + c[1]) / 2, (b[2] + c[2]) / 2]);
        const ca = normalise([(c[0] + a[0]) / 2, (c[1] + a[1]) / 2, (c[2] + a[2]) / 2]);
        const facesOut: Face[] = [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]];
        next.push(...facesOut);
      }
      faces = next;
    }

    for (const [a, b, c] of faces) {
      const place = (p: Vec3): Vec3 => [centre[0] + p[0] * radius, centre[1] + p[1] * radius, centre[2] + p[2] * radius];
      this.triangle(place(a), place(b), place(c), colour);
    }
  }

  triangles(): number {
    return this.data.length / 27;
  }

  buffer(): Float32Array {
    return new Float32Array(this.data);
  }
}

/* ---------------------------------------------------------------- program */

type MeshProgram = {
  program: WebGLProgram;
  viewProjection: WebGLUniformLocation | null;
  model: WebGLUniformLocation | null;
  light: WebGLUniformLocation | null;
  eye: WebGLUniformLocation | null;
  tint: WebGLUniformLocation | null;
  emissive: WebGLUniformLocation | null;
};

const buildMeshProgram = (gl: WebGL2RenderingContext, fail: (reason: string) => void): MeshProgram | null => {
  const compile = (type: number, source: string) => {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      fail(`mesh shader: ${gl.getShaderInfoLog(shader) ?? 'unknown error'}`);
      gl.deleteShader(shader);
      return null;
    }
    return shader;
  };
  const vs = compile(gl.VERTEX_SHADER, MESH_VERTEX);
  const fs = compile(gl.FRAGMENT_SHADER, MESH_FRAGMENT);
  if (!vs || !fs) return null;
  const program = gl.createProgram();
  if (!program) return null;
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    fail(`mesh program: ${gl.getProgramInfoLog(program) ?? 'unknown error'}`);
    return null;
  }
  return {
    program,
    viewProjection: gl.getUniformLocation(program, 'uViewProjection'),
    model: gl.getUniformLocation(program, 'uModel'),
    light: gl.getUniformLocation(program, 'uLight'),
    eye: gl.getUniformLocation(program, 'uEye'),
    tint: gl.getUniformLocation(program, 'uTint'),
    emissive: gl.getUniformLocation(program, 'uEmissive'),
  };
};

const buildGridProgram = (gl: WebGL2RenderingContext, fail: (reason: string) => void) => {
  const compile = (type: number, source: string) => {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      fail(`grid shader: ${gl.getShaderInfoLog(shader) ?? 'unknown error'}`);
      gl.deleteShader(shader);
      return null;
    }
    return shader;
  };
  const vs = compile(gl.VERTEX_SHADER, GRID_VERTEX);
  const fs = compile(gl.FRAGMENT_SHADER, GRID_FRAGMENT);
  if (!vs || !fs) return null;
  const program = gl.createProgram();
  if (!program) return null;
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    fail(`mesh program: ${gl.getProgramInfoLog(program) ?? 'unknown error'}`);
    return null;
  }
  return {
    program,
    viewProjection: gl.getUniformLocation(program, 'uViewProjection'),
    line: gl.getUniformLocation(program, 'uLine'),
    axis: gl.getUniformLocation(program, 'uAxis'),
  };
};

/* --------------------------------------------------------------- viewport */

export class Viewport {
  readonly supported: boolean;
  /** Why the surface is not live, when it is not. Shown verbatim. */
  failure = '';
  private gl: WebGL2RenderingContext | null = null;
  private mesh: MeshProgram | null = null;
  private grid: ReturnType<typeof buildGridProgram> = null;
  private meshBuffer: WebGLBuffer | null = null;
  private gridBuffer: WebGLBuffer | null = null;
  private triangles = 0;
  private frame = 0;
  private raf = 0;
  private yaw = 0.62;
  private pitch = 0.34;
  private distance = 11.5;
  private target: Vec3 = [0, 0.9, 0];
  private last = 0;
  private samples: number[] = [];
  private lastReport = 0;
  private pointer = new Map<number, { x: number; y: number }>();
  private dragging = false;
  private pinch = 0;
  private resizeObserver: ResizeObserver | null = null;
  private themeObserver: MutationObserver | null = null;
  private onStats?: (stats: ViewportStats) => void;
  private lineColour: Vec3 = [0.5, 0.48, 0.44];
  private axisColour: Vec3 = [0.72, 0.45, 0.25];

  constructor(canvas: HTMLCanvasElement, onStats?: (stats: ViewportStats) => void) {
    this.onStats = onStats;
    canvas.addEventListener('webglcontextcreationerror', (event) => {
      const detail = (event as WebGLContextEvent).statusMessage;
      this.failure = `the browser refused a context: ${detail || 'no reason given'}`;
    });
    const gl = canvas.getContext('webgl2', { antialias: true, alpha: true, powerPreference: 'high-performance' });
    this.supported = Boolean(gl);
    if (!gl) {
      this.failure = this.failure || 'this browser did not create a WebGL2 context';
      canvas.dataset.webgl = 'unsupported';
      return;
    }
    if (gl.isContextLost()) {
      this.supported = false;
      this.failure = 'the WebGL2 context was lost before the scene started';
      canvas.dataset.webgl = 'unsupported';
      return;
    }
    this.gl = gl;
    const fail = (reason: string) => {
      this.failure = reason;
    };
    this.mesh = buildMeshProgram(gl, fail);
    this.grid = buildGridProgram(gl, fail);
    if (!this.mesh || !this.grid) {
      this.supported = false;
      this.failure = this.failure || 'the scene shaders did not compile';
      canvas.dataset.webgl = 'unsupported';
      return;
    }
    canvas.dataset.webgl = 'webgl2';

    this.buildScene();
    this.applyTheme(canvas);
    this.attach(canvas);
    this.resize(canvas);

    this.resizeObserver = new ResizeObserver(() => this.resize(canvas));
    this.resizeObserver.observe(canvas);
    this.themeObserver = new MutationObserver(() => this.applyTheme(canvas));
    const root = canvas.closest('.studio');
    if (root) {
      this.themeObserver.observe(root, { attributes: true, attributeFilter: ['data-theme', 'data-contrast'] });
    }

    this.last = performance.now();
    const loop = (now: number) => {
      this.raf = requestAnimationFrame(loop);
      if (document.hidden) {
        this.last = now;
        return;
      }
      this.draw(now, canvas);
    };
    this.raf = requestAnimationFrame(loop);
  }

  private applyTheme(canvas: HTMLCanvasElement): void {
    const style = getComputedStyle(canvas);
    const line = style.getPropertyValue('--s-dim').trim();
    const accent = style.getPropertyValue('--s-accent').trim();
    if (line) this.lineColour = hex(line);
    if (accent) this.axisColour = hex(accent);
  }

  private buildScene(): void {
    const gl = this.gl;
    if (!gl) return;
    const builder = new MeshBuilder();
    const stone = hex('#6f685d');
    const pillar = hex('#4b4740');
    const accent = hex('#e08b47');

    builder.box([0, 0.16, 0], [6.4, 0.32, 6.4], hex('#7d766a'));
    builder.box([0, 0.38, 0], [5.4, 0.12, 5.4], hex('#8a8275'));
    const corners: [number, number][] = [[-2.6, -2.6], [2.6, -2.6], [-2.6, 2.6], [2.6, 2.6]];
    for (const [x, z] of corners) {
      builder.box([x, 1.5, z], [0.34, 2.4, 0.34], pillar);
      builder.box([x, 2.78, z], [0.52, 0.16, 0.52], stone);
    }
    // Back wall, broken in the middle so the scene reads as a courtyard.
    builder.box([-1.9, 0.95, -3.05], [2.6, 1.6, 0.26], stone);
    builder.box([1.9, 0.95, -3.05], [2.6, 1.6, 0.26], stone);
    builder.box([0, 2.55, -3.05], [6.4, 0.22, 0.26], hex('#8a8275'));

    // The model on the podium: 5,120 triangles at detail 4, smooth shaded.
    builder.sphere([0, 1.62, 0], 1.02, 4, accent);

    this.triangles = builder.triangles();
    const buffer = gl.createBuffer();
    this.meshBuffer = buffer;
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, builder.buffer(), gl.STATIC_DRAW);

    // Ground grid: a large quad at y = 0.
    // Wound counter-clockwise seen from above. The other order faces down and is
    // removed by backface culling, which looks exactly like a grid that never drew.
    const plane = new Float32Array([
      -24, 0, -24, 24, 0, 24, 24, 0, -24,
      -24, 0, -24, -24, 0, 24, 24, 0, 24,
    ]);
    const gridBuffer = gl.createBuffer();
    this.gridBuffer = gridBuffer;
    gl.bindBuffer(gl.ARRAY_BUFFER, gridBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, plane, gl.STATIC_DRAW);
  }

  private resize(canvas: HTMLCanvasElement): void {
    const gl = this.gl;
    if (!gl) return;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    const width = Math.max(1, Math.round(canvas.clientWidth * ratio));
    const height = Math.max(1, Math.round(canvas.clientHeight * ratio));
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
  }

  private attach(canvas: HTMLCanvasElement): void {
    canvas.addEventListener('pointerdown', (event) => {
      this.pointer.set(event.pointerId, { x: event.clientX, y: event.clientY });
      this.dragging = true;
      canvas.setPointerCapture(event.pointerId);
      if (this.pointer.size === 2) {
        const points = [...this.pointer.values()];
        const a = points[0];
        const b = points[1];
        if (a && b) this.pinch = Math.hypot(a.x - b.x, a.y - b.y);
      }
    });
    canvas.addEventListener('pointermove', (event) => {
      const previous = this.pointer.get(event.pointerId);
      if (!previous) return;
      const dx = event.clientX - previous.x;
      const dy = event.clientY - previous.y;
      this.pointer.set(event.pointerId, { x: event.clientX, y: event.clientY });
      if (this.pointer.size === 2) {
        const points = [...this.pointer.values()];
        const a = points[0];
        const b = points[1];
        if (a && b) {
          const distance = Math.hypot(a.x - b.x, a.y - b.y);
          if (this.pinch > 0) this.zoom(this.pinch / Math.max(distance, 1));
          this.pinch = distance;
        }
        return;
      }
      if (!this.dragging) return;
      this.yaw -= dx * 0.008;
      this.pitch = Math.min(1.35, Math.max(-0.15, this.pitch + dy * 0.006));
    });
    const release = (event: PointerEvent) => {
      this.pointer.delete(event.pointerId);
      if (this.pointer.size === 0) this.dragging = false;
      this.pinch = 0;
    };
    canvas.addEventListener('pointerup', release);
    canvas.addEventListener('pointercancel', release);
    canvas.addEventListener(
      'wheel',
      (event) => {
        event.preventDefault();
        this.zoom(Math.exp(event.deltaY * 0.0012));
      },
      { passive: false },
    );
    canvas.addEventListener('dblclick', () => this.resetCamera());
  }

  private zoom(factor: number): void {
    this.distance = Math.min(20, Math.max(3.2, this.distance * factor));
  }

  resetCamera(): void {
    this.yaw = 0.62;
    this.pitch = 0.34;
    this.distance = 11.5;
  }

  private draw(now: number, canvas: HTMLCanvasElement): void {
    const gl = this.gl;
    if (!gl || !this.mesh || !this.grid) return;
    // A rAF timestamp is the frame's start time and can predate the
    // `performance.now()` captured when the loop began, which produces a
    // negative interval. Left in, one such sample drags the mean below zero and
    // the readout claims "10000 fps". Ignore non-positive intervals and clamp
    // the top end, where a throttled tab produces a multi-second gap.
    const delta = now - this.last;
    this.last = now;
    if (delta > 0) {
      this.samples.push(Math.min(delta, 100));
      if (this.samples.length > 90) this.samples.shift();
    }

    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.CULL_FACE);
    gl.cullFace(gl.BACK);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    void ratio;

    const eye: Vec3 = [
      this.target[0] + this.distance * Math.cos(this.pitch) * Math.sin(this.yaw),
      this.target[1] + this.distance * Math.sin(this.pitch),
      this.target[2] + this.distance * Math.cos(this.pitch) * Math.cos(this.yaw),
    ];
    const view = lookAt(eye, this.target, [0, 1, 0]);
    const projection = perspective(0.8, canvas.clientWidth / Math.max(1, canvas.clientHeight), 0.1, 80);
    const viewProjection = multiply4(projection, view);

    // Grid first, so the mesh depth-tests over it.
    gl.useProgram(this.grid.program);
    gl.uniformMatrix4fv(this.grid.viewProjection, false, viewProjection);
    gl.uniform3fv(this.grid.line, this.lineColour);
    gl.uniform3fv(this.grid.axis, this.axisColour);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.gridBuffer);
    const gridLocation = gl.getAttribLocation(this.grid.program, 'aPosition');
    gl.enableVertexAttribArray(gridLocation);
    gl.vertexAttribPointer(gridLocation, 3, gl.FLOAT, false, 0, 0);
    gl.depthMask(false);
    gl.drawArrays(gl.TRIANGLES, 0, 6);
    gl.depthMask(true);

    // Mesh.
    const mesh = this.mesh;
    gl.useProgram(mesh.program);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.meshBuffer);
    const stride = 9 * 4;
    const position = gl.getAttribLocation(mesh.program, 'aPosition');
    const normal = gl.getAttribLocation(mesh.program, 'aNormal');
    const colour = gl.getAttribLocation(mesh.program, 'aColour');
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 3, gl.FLOAT, false, stride, 0);
    gl.enableVertexAttribArray(normal);
    gl.vertexAttribPointer(normal, 3, gl.FLOAT, false, stride, 12);
    gl.enableVertexAttribArray(colour);
    gl.vertexAttribPointer(colour, 3, gl.FLOAT, false, stride, 24);

    gl.uniformMatrix4fv(mesh.viewProjection, false, viewProjection);
    gl.uniformMatrix4fv(mesh.model, false, translation(0, 0, 0));
    gl.uniform3f(mesh.light, 4.5, 7.5, 3.0);
    gl.uniform3fv(mesh.eye, eye);
    gl.uniform3f(mesh.tint, 1, 1, 1);
    gl.uniform1f(mesh.emissive, 0.04);
    gl.drawArrays(gl.TRIANGLES, 0, this.triangles * 3);

    // Emissive halo under the sphere? A second, slightly scaled draw would need
    // blending order; the light term already carries the accent colour.

    this.frame += 1;
    if (now - this.lastReport > 450) {
      this.lastReport = now;
      // Median, not mean: a single long frame from a resize or a garbage
      // collection should not move the number the user reads.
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
        triangles: this.triangles,
        draws: 2,
      });
    }
  }

  dispose(): void {
    cancelAnimationFrame(this.raf);
    this.resizeObserver?.disconnect();
    this.themeObserver?.disconnect();
    const gl = this.gl;
    if (!gl) return;
    if (this.meshBuffer) gl.deleteBuffer(this.meshBuffer);
    if (this.gridBuffer) gl.deleteBuffer(this.gridBuffer);
    if (this.mesh) gl.deleteProgram(this.mesh.program);
    if (this.grid) gl.deleteProgram(this.grid.program);
    // Deliberately not `WEBGL_lose_context` here: React StrictMode mounts,
    // unmounts and remounts this effect in development, and the canvas reuses
    // the same context object. Losing it would leave the second mount compiling
    // shaders against a dead context. The canvas is discarded with the component,
    // so the browser reclaims the context on its own.
    this.gl = null;
  }
}
