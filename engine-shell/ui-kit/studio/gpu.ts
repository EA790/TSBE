/**
 * A WebGL2 throughput probe.
 *
 * Two timings, both taken with `performance.now` after `gl.finish()` so the GPU
 * work is actually included:
 *
 * 1. Vertex throughput — a small viewport drawing many triangles.
 * 2. Fill rate — a full-screen quad with a deliberately heavy fragment shader.
 *
 * A browser cannot read a vendor spec sheet or ask Vulkan anything, so this is
 * what "real GPU measurement" can honestly mean in a tab. The result is handed
 * to Rust (`studio_device_measured_json`) which decides the quality tier; this
 * module never grades itself.
 *
 * If WebGL2 is unavailable the probe returns `null` and the caller keeps the
 * profile estimate instead of inventing numbers.
 */

import { initCore, studioDevice, studioDeviceMeasured, type StudioDevice } from '../../core-bridge';
import { inferredProfile } from './model';

export type GpuProbe = {
  renderer: string;
  vendor: string;
  /** Triangles sustained in one 60 fps frame. */
  trianglesPerFrame: number;
  /** Milliseconds per frame in the triangle pass. */
  frameMs: number;
  /** Full-screen fill in megapixels per second. */
  fillMpps: number;
  /** `navigator.deviceMemory` in MB, 0 when withheld. */
  ramMb: number;
  /** True when the renderer string was masked by the browser. */
  masked: boolean;
  /** Largest 2D texture the context reports, in pixels. */
  maxTexture: number;
  /** MSAA samples the default framebuffer accepts. */
  samples: number;
};

const TRIANGLES_PER_DRAW = 60_000;
const DRAWS_PER_SAMPLE = 4;
const TRIANGLE_SAMPLES = 5;
const FILL_SIZE = 256;
const FILL_SAMPLES = 6;

/**
 * Ceilings for a believable reading. A 60 fps frame cannot contain more
 * triangles than a GPU can produce in 16.7 ms; when a measurement lands above
 * these, the driver dropped the work rather than performing it and the probe
 * returns null. Guessing a number would be worse than admitting the context
 * could not be timed.
 */
const MAX_TRIANGLES_PER_FRAME = 12_000_000;
const MAX_FILL_MPPS = 30_000;

const VERTEX = `#version 300 es
in vec3 position;
uniform mat4 viewProjection;
uniform float time;
out float shade;
void main() {
  vec3 p = position;
  // A little motion so the compiler cannot hoist the vertex work away.
  p.y += sin(time + p.x) * 0.001;
  shade = clamp(0.35 + p.z * 0.05, 0.0, 1.0);
  gl_Position = viewProjection * vec4(p, 1.0);
}`;

const TRIANGLE_FRAGMENT = `#version 300 es
precision mediump float;
in float shade;
out vec4 colour;
void main() {
  colour = vec4(shade * 0.6, shade * 0.5, shade * 0.4, 1.0);
}`;

// A full-screen pass whose cost is dominated by fragment work, not by vertex
// count: 32 trigonometric terms per pixel.
const FILL_VERTEX = `#version 300 es
in vec2 corner;
out vec2 uv;
void main() {
  uv = corner * 0.5 + 0.5;
  gl_Position = vec4(corner, 0.0, 1.0);
}`;

const FILL_FRAGMENT = `#version 300 es
precision highp float;
in vec2 uv;
uniform float seed;
out vec4 colour;
void main() {
  vec2 p = uv * 8.0 + seed;
  float sum = 0.0;
  for (int i = 0; i < 32; i++) {
    float f = float(i) * 0.17;
    sum += sin(p.x * (1.0 + f) + cos(p.y * (2.0 - f)));
  }
  float v = fract(sum * 0.03125);
  colour = vec4(v, 1.0 - v, v * 0.5, 1.0);
}`;

const compile = (gl: WebGL2RenderingContext, type: number, source: string): WebGLShader | null => {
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

const link = (gl: WebGL2RenderingContext, vertex: string, fragment: string) => {
  const vs = compile(gl, gl.VERTEX_SHADER, vertex);
  const fs = compile(gl, gl.FRAGMENT_SHADER, fragment);
  if (!vs || !fs) {
    if (vs) gl.deleteShader(vs);
    if (fs) gl.deleteShader(fs);
    return null;
  }
  const program = gl.createProgram();
  if (!program) return null;
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }
  return program;
};

const mat4 = (() => {
  // Column-major, matching GLSL.
  const out = new Float32Array(16);
  out[0] = 1;
  out[5] = 1;
  out[10] = 1;
  out[15] = 1;
  return out;
})();

/**
 * A projection that spreads the triangles across the viewport without any
 * perspective divide blowing them up; the probe measures raster and vertex cost,
 * not a pretty picture.
 */
function probeMatrix(): Float32Array {
  const near = 0.1;
  const far = 100;
  const f = 1 / Math.tan((60 * Math.PI) / 360);
  const matrix = mat4.slice() as Float32Array;
  matrix[0] = f;
  matrix[5] = f;
  matrix[10] = (far + near) / (near - far);
  matrix[11] = -1;
  matrix[14] = (2 * far * near) / (near - far);
  matrix[15] = 0;
  return matrix;
}

export async function probeGpu(): Promise<GpuProbe | null> {
  if (typeof document === 'undefined') return null;
  const canvas = document.createElement('canvas');
  const gl = canvas.getContext('webgl2', {
    antialias: false,
    depth: true,
    powerPreference: 'high-performance',
    preserveDrawingBuffer: false,
  });
  if (!gl) return null;

  const debug = gl.getExtension('WEBGL_debug_renderer_info');
  const rawRenderer = debug
    ? String(gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) ?? '')
    : String(gl.getParameter(gl.RENDERER) ?? '');
  const vendor = debug
    ? String(gl.getParameter(debug.UNMASKED_VENDOR_WEBGL) ?? '')
    : String(gl.getParameter(gl.VENDOR) ?? '');
  const masked = !debug || rawRenderer.trim() === '' || /webkit webgl/i.test(rawRenderer);

  const nav = navigator as Navigator & { deviceMemory?: number };
  const ramMb = Math.round((nav.deviceMemory ?? 0) * 1024);

  const triangleProgram = link(gl, VERTEX, TRIANGLE_FRAGMENT);
  const fillProgram = link(gl, FILL_VERTEX, FILL_FRAGMENT);
  let trianglesPerFrame = 0;
  let frameMs = 0;
  let fillMpps = 0;

  if (triangleProgram) {
    // One buffer of TRIANGLES_PER_DRAW independent triangles, offset along z so
    // they do not all collapse onto the same pixels.
    const vertices = new Float32Array(TRIANGLES_PER_DRAW * 3 * 3);
    for (let i = 0; i < TRIANGLES_PER_DRAW; i += 1) {
      const base = i * 9;
      const x = ((i % 100) / 100) * 2 - 1;
      const y = ((Math.floor(i / 100) % 100) / 100) * 2 - 1;
      vertices[base] = x;
      vertices[base + 1] = y;
      vertices[base + 2] = -2;
      vertices[base + 3] = x + 0.01;
      vertices[base + 4] = y;
      vertices[base + 5] = -2;
      vertices[base + 6] = x;
      vertices[base + 7] = y + 0.01;
      vertices[base + 8] = -2;
    }
    const buffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
    const location = gl.getAttribLocation(triangleProgram, 'position');
    gl.enableVertexAttribArray(location);
    gl.vertexAttribPointer(location, 3, gl.FLOAT, false, 0, 0);
    gl.useProgram(triangleProgram);
    gl.uniformMatrix4fv(gl.getUniformLocation(triangleProgram, 'viewProjection'), false, probeMatrix());
    gl.viewport(0, 0, 256, 256);
    gl.clearColor(0, 0, 0, 1);
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);

    const timeUniform = gl.getUniformLocation(triangleProgram, 'time');
    const drawAll = (offset: number) => {
      gl.uniform1f(timeUniform, offset);
      for (let d = 0; d < DRAWS_PER_SAMPLE; d += 1) {
        gl.drawArrays(gl.TRIANGLES, 0, TRIANGLES_PER_DRAW * 3);
      }
    };

    // Warm up outside the timing: the first draw pays for shader specialisation,
    // and on a software rasteriser that cost is larger than the measurement.
    for (let i = 0; i < 2; i += 1) drawAll(i * 0.01);
    gl.finish();
    await new Promise((resolve) => setTimeout(resolve, 0));

    // A fixed sample count, not a time-bounded loop: a loop that keeps drawing
    // until a clock advances hangs when the driver batches work instead of
    // executing it, and the tab stops responding.
    const started = performance.now();
    for (let i = 0; i < TRIANGLE_SAMPLES; i += 1) drawAll(i * 0.013);
    gl.finish();
    const elapsed = performance.now() - started;

    const drawn = TRIANGLE_SAMPLES * DRAWS_PER_SAMPLE * TRIANGLES_PER_DRAW;
    if (elapsed > 0.5) {
      const perSecond = (drawn / elapsed) * 1000;
      const perFrame = Math.round(perSecond / 60);
      if (perFrame > 0 && perFrame <= MAX_TRIANGLES_PER_FRAME) trianglesPerFrame = perFrame;
      frameMs = elapsed / (TRIANGLE_SAMPLES * DRAWS_PER_SAMPLE);
    }
    gl.deleteBuffer(buffer);
  }

  if (fillProgram) {
    const buffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const location = gl.getAttribLocation(fillProgram, 'corner');
    gl.enableVertexAttribArray(location);
    gl.vertexAttribPointer(location, 2, gl.FLOAT, false, 0, 0);
    gl.useProgram(fillProgram);
    gl.viewport(0, 0, FILL_SIZE, FILL_SIZE);
    const seed = gl.getUniformLocation(fillProgram, 'seed');

    for (let i = 0; i < 2; i += 1) gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.finish();
    await new Promise((resolve) => setTimeout(resolve, 0));

    const started = performance.now();
    for (let i = 0; i < FILL_SAMPLES; i += 1) {
      gl.uniform1f(seed, i * 0.017);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    }
    gl.finish();
    const elapsed = performance.now() - started;

    const pixels = FILL_SAMPLES * FILL_SIZE * FILL_SIZE;
    if (elapsed > 0.5) {
      const mpps = (pixels / elapsed) * 1000 / 1_000_000;
      if (mpps > 0 && mpps <= MAX_FILL_MPPS) fillMpps = mpps;
    }
    gl.deleteBuffer(buffer);
  }

  // Read the limits before the context is released: a lost context answers
  // null to every getParameter call.
  const maxTexture = Number(gl.getParameter(gl.MAX_TEXTURE_SIZE) ?? 0);
  const samples = Number(gl.getParameter(gl.MAX_SAMPLES) ?? 0);

  if (triangleProgram) gl.deleteProgram(triangleProgram);
  if (fillProgram) gl.deleteProgram(fillProgram);
  // Let the probe context go: browsers cap the number of live contexts.
  gl.getExtension('WEBGL_lose_context')?.loseContext();

  // If either phase could not be timed, the reading is not trustworthy. A
  // software rasteriser batches draws and reports frames of a fraction of a
  // millisecond with no fill rate at all; the triangle figure that survives is
  // an artefact of the batching, not a measurement of the GPU. Half a reading
  // is worse than none, because it is quoted as "measured".
  if (trianglesPerFrame === 0 || fillMpps === 0) return null;

  return {
    renderer: rawRenderer.slice(0, 160),
    vendor: vendor.slice(0, 120),
    trianglesPerFrame,
    frameMs: Number(frameMs.toFixed(3)),
    fillMpps: Math.round(fillMpps),
    ramMb,
    masked,
    maxTexture,
    samples,
  };
}

/* ---------------------------------------------------------- device grading */

/** The Device Specs Check as one value: the graded report, whether it came from
 *  a measurement or an estimate, and the sentence explaining which. */
export type DeviceMeasure = {
  device: StudioDevice | null;
  /** False only when a real probe was graded by Rust. */
  assumed: boolean;
  /** The evidence line: the GPU string, or the browser facts behind a guess. */
  why: string;
};

let cached: Promise<DeviceMeasure> | null = null;

/**
 * Measure the GPU, hand the numbers to Rust, and fall back to a labelled
 * estimate only when the probe or the grading fails. The promise is cached so
 * a page change does not re-run a ~250 ms benchmark.
 */
export function measureDevice(): Promise<DeviceMeasure> {
  cached ??= run();
  return cached;
}

async function run(): Promise<DeviceMeasure> {
  await initCore();
  const probe = await probeGpu();
  if (probe) {
    const measured = await studioDeviceMeasured({
      renderer: probe.renderer,
      vendor: probe.vendor,
      trianglesPerFrame: probe.trianglesPerFrame,
      frameMs: probe.frameMs,
      fillMpps: probe.fillMpps,
      ramMb: probe.ramMb,
    });
    if (measured) {
      return {
        device: measured,
        assumed: false,
        why: `${probe.renderer || 'an unidentified GPU'}${probe.masked ? ' (renderer masked)' : ''}, measured in this browser`,
      };
    }
  }
  const { profile, why } = inferredProfile();
  const device = await studioDevice(profile);
  return { device, assumed: true, why };
}

/** Test seam: forget the cached reading. */
export function forgetDeviceMeasure(): void {
  cached = null;
}
