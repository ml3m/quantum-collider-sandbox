use bytemuck::{Pod, Zeroable};
use eframe::{
    egui,
    egui_wgpu::{self, wgpu},
};
use glam::{Mat3, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Camera {
    rotation: [[f32; 4]; 3],
    scale: [f32; 3],
    pub world_per_point: f32,
    pub cinematic: f32,
    distance: f32,
    viewport: [f32; 2],
}

impl Camera {
    pub fn new(size: egui::Vec2, half: f32, rotation: Mat3, zoom: f32) -> Self {
        // A fixed span avoids changing magnification as the box rotates.
        let world_per_point = 3.15 * half / (size.x.min(size.y) * zoom.max(0.01));
        Self {
            rotation: rotation.to_cols_array_2d().map(|[x, y, z]| [x, y, z, 0.]),
            scale: [
                2. / (size.x * world_per_point),
                2. / (size.y * world_per_point),
                -0.2 / half,
            ],
            world_per_point,
            cinematic: 0.,
            distance: 1.8 * half,
            viewport: [size.x, size.y],
        }
    }
}

// Shared layout for solids, transparent line segments and effect sprites.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Instance {
    pub pos: [f32; 3],
    size: f32,
    pub end: [f32; 3],
    pub rgba: [u8; 4],
}

impl Instance {
    pub fn object(center: Vec3, radius: f32, rgb: [f32; 3]) -> Self {
        Self::line(center, Vec3::ZERO, rgb, 1., radius)
    }

    pub fn line(start: Vec3, end: Vec3, [r, g, b]: [f32; 3], alpha: f32, width: f32) -> Self {
        Self {
            pos: start.to_array(),
            size: width,
            end: end.to_array(),
            rgba: [r, g, b, alpha].map(|c| (255. * c + 0.5) as u8),
        }
    }
}

pub(super) struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    camera: wgpu::Buffer,
    frame: Frame,
}

// The callback holds cheap wgpu handles only. CPU staging memory stays in View.
#[derive(Clone)]
pub(super) struct Frame {
    background: wgpu::RenderPipeline,
    cinematic: bool,
    pipelines: [wgpu::RenderPipeline; 4],
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    ends: [u32; 4],
}

fn instance_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("collider instances"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

const SHADER: &str = include_str!("view.wgsl");

#[test]
fn shader_and_uniform_layout_are_valid() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let module = wgsl::parse_str(SHADER).unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    let uniform = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("camera"))
        .unwrap()
        .1;
    let wgpu::naga::TypeInner::Struct { span, .. } = module.types[uniform.ty].inner else {
        panic!()
    };
    assert_eq!(span as usize, size_of::<Camera>());
}

impl Renderer {
    pub fn new(rs: &egui_wgpu::RenderState) -> Self {
        let device = &rs.device;
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("collider camera"),
            size: size_of::<Camera>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("collider camera"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(camera.size()),
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("collider camera"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("collider"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("collider view"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let instances = [wgpu::VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x3, 2 => Unorm8x4],
        }];
        let pipeline = |vertex: &str, fragment: &str, solid: bool, buffers: &[_]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    buffers,
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(solid),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: rs.target_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[("srgb_target", f64::from(rs.target_format.is_srgb()))],
                        ..Default::default()
                    },
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let frame = Frame {
            background: pipeline("fullscreen", "sky", false, &[]),
            cinematic: false,
            pipelines: [
                pipeline("sprite", "sphere", true, &instances),
                pipeline("cube", "surface", true, &instances),
                pipeline("line", "stroke", false, &instances),
                pipeline("sprite", "effect", false, &instances),
            ],
            bind_group,
            instances: instance_buffer(device, 4096),
            ends: [0; 4],
        };
        Self {
            device: device.clone(),
            queue: rs.queue.clone(),
            camera,
            frame,
        }
    }

    pub fn upload(
        &mut self,
        camera: Camera,
        items: &[Instance],
        spheres: u32,
        solids: u32,
        lines: u32,
    ) -> Frame {
        let data = bytemuck::cast_slice(items);
        let frame = &mut self.frame;
        if data.len() as u64 > frame.instances.size() {
            frame.instances = instance_buffer(&self.device, data.len().next_power_of_two() as u64);
        }
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(&camera));
        self.queue.write_buffer(&frame.instances, 0, data);
        frame.cinematic = camera.cinematic > 0.5;
        frame.ends = [spheres, solids, lines, items.len() as u32];
        frame.clone()
    }
}

impl egui_wgpu::CallbackTrait for Frame {
    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &egui_wgpu::CallbackResources,
    ) {
        pass.set_bind_group(0, &self.bind_group, &[]);
        if self.cinematic {
            pass.set_pipeline(&self.background);
            pass.draw(0..3, 0..1);
        }
        pass.set_vertex_buffer(0, self.instances.slice(..));
        let mut start = 0;
        for ((pipeline, end), vertices) in self.pipelines.iter().zip(self.ends).zip([6, 18, 6, 6]) {
            if start < end {
                pass.set_pipeline(pipeline);
                pass.draw(0..vertices, start..end);
            }
            start = end;
        }
    }
}
