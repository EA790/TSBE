//! wgpu renderer: the part of the 3D layer that actually talks to the GPU.
//!
//! `tsbe-core::render` decides *what* to draw (culling, depth order, matrix);
//! this crate owns the device, the pipeline and the submission. Splitting them
//! keeps the scene graph unit-testable and the GPU code small enough to read.
//!
//! The renderer draws indexed, depth-tested triangles with a single uniform
//! view-projection matrix. Offscreen rendering is a first-class path, not a test
//! hack: `render_to_rgba` renders into a texture and reads it back, which is how
//! the checks prove pixels were really written instead of trusting a pipeline
//! that silently produced nothing.

use tsbe_core::math::Mat4;
use tsbe_core::Vec3;

/// Colour target format. sRGB keeps the offscreen path matching what a surface
/// would present.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// A cube as 24 vertices (flat normals per face) and 36 indices.
///
/// Flat normals rather than 8 shared vertices: a shared cube's averaged normals
/// shade every face identically, which would make a "lit cube" test pass even if
/// lighting were broken.
pub fn cube() -> (Vec<Vertex>, Vec<u32>) {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]]),
        ([0.0, 0.0, -1.0], [[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0]]),
        ([1.0, 0.0, 0.0], [[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]]),
        ([-1.0, 0.0, 0.0], [[-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, -1.0]]),
        ([0.0, 1.0, 0.0], [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]]),
        ([0.0, -1.0, 0.0], [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]]),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        for corner in corners {
            vertices.push(Vertex { position: corner, normal });
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices)
}

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>) -> VertexOut {
    var out: VertexOut;
    out.clip = uniforms.view_proj * vec4<f32>(position, 1.0);
    out.normal = normal;
    out.world = position;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Two-sided: a face lit from behind would otherwise be black, which reads
    // as a missing face rather than a shaded one.
    let n = normalize(in.normal);
    let light = normalize(vec3<f32>(0.4, 0.9, 0.6));
    let lambert = abs(dot(n, light));
    let base = vec3<f32>(0.35, 0.55, 0.9);
    let tinted = base * (0.25 + 0.75 * lambert);
    return vec4<f32>(tinted, 1.0);
}
"#;

/// Everything needed to draw frames.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    adapter_name: String,
    backend: String,
}

impl Renderer {
    /// Creates a renderer on the first available adapter.
    ///
    /// Returns `Err` with the reason rather than panicking: a headless CI box
    /// without a driver should be able to skip GPU checks deliberately.
    pub fn new() -> Result<Renderer, String> {
        // `new_without_display_handle`: offscreen rendering needs no surface,
        // and this keeps the native path independent of any window system.
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::all();
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|error| format!("no GPU adapter: {error}"))?;

        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("tsbe-device"),
            ..Default::default()
        }))
        .map_err(|error| format!("no GPU device: {error}"))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tsbe-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let (vertices, indices) = cube();
        let vertex_bytes = vertices
            .iter()
            .flat_map(|v| {
                let mut floats = Vec::with_capacity(6);
                floats.extend_from_slice(&v.position);
                floats.extend_from_slice(&v.normal);
                floats.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>()
            })
            .collect::<Vec<u8>>();
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tsbe-vertices"),
            size: vertex_bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertex_buffer, 0, &vertex_bytes);

        // Index buffers must be 4-byte aligned, which u32 already is.
        let index_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tsbe-indices"),
            size: index_bytes.len() as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&index_buffer, 0, &index_bytes);

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tsbe-uniforms"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tsbe-bind-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tsbe-bind-group"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tsbe-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tsbe-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Renderer {
            device,
            queue,
            pipeline,
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count: indices.len() as u32,
            uniform,
            bind_group,
            adapter_name: info.name.clone(),
            backend: format!("{:?}", info.backend),
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn backend(&self) -> &str {
        &self.backend
    }

    /// Renders one frame into an offscreen RGBA8 texture and reads it back.
    ///
    /// The readback exists because a render pass that writes nothing still
    /// "succeeds", so only inspecting pixels can tell a real draw from a silent
    /// one.
    pub fn render_to_rgba(&self, width: u32, height: u32, camera: &Camera) -> Result<Vec<u8>, String> {
        let width = width.max(1);
        let height = height.max(1);
        let aspect = width as f64 / height as f64;

        let view_proj = camera.view_projection(aspect, 0.1, 100.0);
        let mut uniform_bytes = Vec::with_capacity(64);
        for value in view_proj.m {
            uniform_bytes.extend_from_slice(&(value as f32).to_le_bytes());
        }
        self.queue.write_buffer(&self.uniform, 0, &uniform_bytes);

        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tsbe-color"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());

        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tsbe-depth"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        // 256-byte row alignment is the WebGPU requirement for texture copies.
        let unpadded = width * 4;
        let padded = unpadded.div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tsbe-readback"),
            size: (padded * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tsbe-encoder") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tsbe-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.06,
                            b: 0.09,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .map_err(|error| format!("wait failed: {error}"))?;
        receiver
            .recv()
            .map_err(|_| "map callback dropped".to_string())?
            .map_err(|error| format!("map failed: {error}"))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|error| format!("map range failed: {error}"))?;
        let mut pixels = Vec::with_capacity((unpadded * height) as usize);
        for row in 0..height {
            let start = (row * padded) as usize;
            pixels.extend_from_slice(&mapped[start..start + unpadded as usize]);
        }
        drop(mapped);
        readback.unmap();
        Ok(pixels)
    }
}

/// A camera in the form the core's scene builder expects.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov: f64,
}

impl Camera {
    pub fn looking_at(eye: Vec3, target: Vec3) -> Camera {
        Camera {
            eye,
            target,
            up: Vec3::new(0.0, 1.0, 0.0),
            fov: 60.0_f64.to_radians(),
        }
    }

    pub fn view_projection(&self, aspect: f64, near: f64, far: f64) -> Mat4 {
        let projection = Mat4::perspective(self.fov, aspect, near, far);
        let view = Mat4::look_at(self.eye, self.target, self.up);
        projection.multiply(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre(pixels: &[u8], width: u32, height: u32) -> [u8; 4] {
        let index = (((height / 2) * width + width / 2) * 4) as usize;
        [pixels[index], pixels[index + 1], pixels[index + 2], pixels[index + 3]]
    }

    #[test]
    fn the_cube_has_twelve_triangles() {
        let (vertices, indices) = cube();
        assert_eq!(vertices.len(), 24);
        assert_eq!(indices.len(), 36);
    }

    #[test]
    fn a_frame_draws_the_cube() {
        let renderer = match Renderer::new() {
            Ok(renderer) => renderer,
            Err(reason) => {
                // No GPU on this machine: say so rather than failing silently.
                eprintln!("skipping GPU check: {reason}");
                return;
            }
        };
        let width = 96;
        let height = 96;
        let camera = Camera::looking_at(Vec3::new(2.5, 2.0, 3.5), Vec3::ZERO);
        let pixels = renderer.render_to_rgba(width, height, &camera).expect("frame renders");
        assert_eq!(pixels.len(), (width * height * 4) as usize);

        let pixel = centre(&pixels, width, height);
        let clear = [13u8, 15, 23];
        let distance = (0..3)
            .map(|i| (pixel[i] as i32 - clear[i] as i32).abs())
            .max()
            .unwrap_or(0);
        assert!(distance > 20, "centre pixel {pixel:?} looks like background");
        assert_eq!(pixel[3], 255, "the cube must be opaque");

        // Shading must vary across faces; one flat colour means the normals or
        // the light are not reaching the fragment stage.
        let mut distinct = std::collections::HashSet::new();
        for y in 0..height {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                if pixels[i] as i32 + pixels[i + 1] as i32 + pixels[i + 2] as i32 > 60 {
                    distinct.insert([pixels[i], pixels[i + 1], pixels[i + 2]]);
                }
            }
        }
        assert!(distinct.len() > 3, "expected shaded faces, got {distinct:?}");
        assert!(!renderer.adapter_name().is_empty());
    }
}
