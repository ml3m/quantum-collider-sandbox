use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use collider::{
    catalog::species,
    sim::{C, World},
};
use eframe::wgpu::{self, BufferUsages as Usage, util::DeviceExt};
use std::sync::mpsc;

const WGSL: &str = include_str!("plasma.wgsl");
const GROUP: u32 = 128;
pub(super) const BATCH: u32 = 16;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Params {
    count: u32,
    side: u32,
    half_box: f32,
    dt: f32,
    cutoff2: f32,
    soft2: f32,
    coulomb: f32,
    c2: f32,
}

impl Params {
    fn new(world: &World) -> Self {
        let c = world.cfg;
        Self {
            count: world.len() as u32,
            side: ((2. * c.half / c.cutoff).floor() as u32).max(1),
            half_box: c.half as f32,
            dt: c.dt as f32,
            cutoff2: c.cutoff.powi(2) as f32,
            soft2: c.soft.powi(2) as f32,
            coulomb: c.coulomb as f32,
            c2: C.powi(2) as f32,
        }
    }
}

pub(super) struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    drift: wgpu::ComputePipeline,
    clear: wgpu::ComputePipeline,
    insert: wgpu::ComputePipeline,
    initial: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
}

pub(super) struct Plasma {
    group: wgpu::BindGroup,
    particles: u32,
    cells: u32,
    outputs: [wgpu::Buffer; 3],
}

impl Plasma {
    pub fn particles(&self) -> usize {
        self.particles as usize
    }

    pub fn storage_bytes(&self) -> u64 {
        u64::from(self.particles) * 52 + u64::from(self.cells) * 4
    }
}

pub(super) struct Timer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    staging: wgpu::Buffer,
    pub step_ms: Vec<f64>,
    pub rebuild_ms: Vec<f64>,
}

// wgpu's default handler panics on validation errors. Report the actual
// device error even if it also caused a later poll or map operation to fail.
fn checked<T>(device: &wgpu::Device, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = f();
    for scope in [validation, internal, oom] {
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.into());
        }
    }
    result
}

impl Gpu {
    fn initialized_buffer(&self, label: &str, contents: &[u8], usage: Usage) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
    }

    pub fn new(allow_software: bool) -> Result<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        }))
        .context("No wgpu compute adapter available")?;
        let info = adapter.get_info();
        println!(
            "adapter={:?} type={:?} backend={:?} driver={:?} info={:?}",
            info.name, info.device_type, info.backend, info.driver, info.driver_info
        );
        let name = info.name.to_lowercase();
        if matches!(
            info.device_type,
            wgpu::DeviceType::Cpu | wgpu::DeviceType::Other
        ) || [
            "llvmpipe",
            "lavapipe",
            "swiftshader",
            "software",
            "basic render",
        ]
        .iter()
        .any(|s| name.contains(s))
        {
            ensure!(
                allow_software,
                "Software or unclassified adapter. Use --allow-software for functional testing only"
            );
            eprintln!(
                "Software or unclassified adapter: timings do not establish hardware GPU performance"
            );
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
            ..Default::default()
        }))
        .context("Requesting compute device")?;
        checked(&device, || {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("plasma"),
                source: wgpu::ShaderSource::Wgsl(WGSL.into()),
            });
            let entries = [0, 1, 2, 3, 4, 5].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: if binding == 0 {
                        wgpu::BufferBindingType::Uniform
                    } else {
                        wgpu::BufferBindingType::Storage { read_only: false }
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("plasma"),
                entries: &entries,
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("plasma"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = |entry| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            };
            Ok(Self {
                device: device.clone(),
                queue,
                layout,
                drift: pipeline("drift"),
                clear: pipeline("clear_heads"),
                insert: pipeline("insert"),
                initial: pipeline("initial_force"),
                finish: pipeline("finish_step"),
            })
        })
    }

    fn buffer(&self, label: &str, size: u64, usage: Usage) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    pub fn upload(&self, world: &World) -> Result<Plasma> {
        let params = Params::new(world);
        let particles = params.count;
        let cells = params.side.checked_pow(3).context("Cell grid too large")?;
        let size = u64::from(particles) * 16;
        let limits = self.device.limits();
        ensure!(
            size.max(u64::from(cells) * 4) <= limits.max_storage_buffer_binding_size
                && size * 3 <= limits.max_buffer_size
                && particles.max(cells).div_ceil(GROUP)
                    <= limits.max_compute_workgroups_per_dimension,
            "Plasma exceeds adapter buffer or dispatch limits"
        );
        let state = checked(&self.device, || {
            let params =
                self.initialized_buffer("params", bytemuck::bytes_of(&params), Usage::UNIFORM);
            let upload = |label, vectors: &[glam::DVec3], charge| {
                let data: Vec<_> = vectors
                    .iter()
                    .zip(&world.kind)
                    .map(|(v, &k)| {
                        let s = species(k);
                        [
                            v.x as f32,
                            v.y as f32,
                            v.z as f32,
                            if charge {
                                s.charge as f32
                            } else {
                                s.mass as f32
                            },
                        ]
                    })
                    .collect();
                self.initialized_buffer(
                    label,
                    bytemuck::cast_slice(&data),
                    Usage::STORAGE | Usage::COPY_SRC,
                )
            };
            let x = upload("positions", &world.x, true);
            let p = upload("momenta", &world.p, false);
            let fields = self.buffer("fields", size, Usage::STORAGE | Usage::COPY_SRC);
            let heads = self.buffer("heads", u64::from(cells) * 4, Usage::STORAGE);
            let links = self.buffer("links", u64::from(particles) * 4, Usage::STORAGE);
            let entries = [&params, &x, &p, &fields, &heads, &links]
                .into_iter()
                .enumerate()
                .map(|(binding, buf)| wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource: buf.as_entire_binding(),
                })
                .collect::<Vec<_>>();
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("plasma"),
                layout: &self.layout,
                entries: &entries,
            });
            Ok(Plasma {
                group,
                particles,
                cells,
                outputs: [x, p, fields],
            })
        })?;
        checked(&self.device, || {
            let mut encoder = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_bind_group(0, &state.group, &[]);
                pass.set_pipeline(&self.clear);
                pass.dispatch_workgroups(state.cells.div_ceil(GROUP), 1, 1);
            }
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_bind_group(0, &state.group, &[]);
                pass.set_pipeline(&self.insert);
                pass.dispatch_workgroups(particles.div_ceil(GROUP), 1, 1);
            }
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_bind_group(0, &state.group, &[]);
                pass.set_pipeline(&self.initial);
                pass.dispatch_workgroups(particles.div_ceil(GROUP), 1, 1);
            }
            self.submit(encoder)
        })?;
        Ok(state)
    }

    fn submit(&self, encoder: wgpu::CommandEncoder) -> Result<()> {
        self.queue.submit([encoder.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(())
    }

    fn read<T: Pod>(&self, buffer: &wgpu::Buffer, bytes: u64) -> Result<Vec<T>> {
        let slice = buffer.slice(..bytes);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv().context("Lost map callback")??;
        let data = bytemuck::cast_slice(&slice.get_mapped_range()).to_vec();
        buffer.unmap();
        Ok(data)
    }

    pub fn download(&self, state: &Plasma) -> Result<Vec<[f32; 4]>> {
        checked(&self.device, || {
            let bytes = state.outputs[0].size();
            let staging = self.buffer("snapshot", 3 * bytes, Usage::MAP_READ | Usage::COPY_DST);
            let mut encoder = self.device.create_command_encoder(&Default::default());
            for (i, source) in state.outputs.iter().enumerate() {
                encoder.copy_buffer_to_buffer(source, 0, &staging, i as u64 * bytes, bytes);
            }
            self.submit(encoder)?;
            self.read(&staging, 3 * bytes)
        })
    }

    pub fn timer(&self) -> Result<Option<Timer>> {
        if !self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return Ok(None);
        }
        checked(&self.device, || {
            let count = 4 * BATCH;
            let bytes = u64::from(count) * 8;
            Ok(Some(Timer {
                queries: self.device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("plasma timings"),
                    ty: wgpu::QueryType::Timestamp,
                    count,
                }),
                resolve: self.buffer("resolve", bytes, Usage::QUERY_RESOLVE | Usage::COPY_SRC),
                staging: self.buffer("timestamps", bytes, Usage::COPY_DST | Usage::MAP_READ),
                step_ms: vec![],
                rebuild_ms: vec![],
            }))
        })
    }

    pub fn advance(
        &self,
        state: &Plasma,
        mut steps: u32,
        mut timer: Option<&mut Timer>,
    ) -> Result<()> {
        while steps > 0 {
            let batch = steps.min(BATCH);
            checked(&self.device, || {
                let mut encoder = self.device.create_command_encoder(&Default::default());
                for i in 0..batch {
                    let base = 4 * i;
                    // Separate passes establish global dependencies between every stage.
                    for (label, start, end, pipeline, workgroups) in [
                        (
                            "drift",
                            Some(base),
                            None,
                            &self.drift,
                            state.particles.div_ceil(GROUP),
                        ),
                        (
                            "clear cells",
                            Some(base + 1),
                            None,
                            &self.clear,
                            state.cells.div_ceil(GROUP),
                        ),
                        (
                            "insert cells",
                            None,
                            Some(base + 2),
                            &self.insert,
                            state.particles.div_ceil(GROUP),
                        ),
                        (
                            "force and kick",
                            None,
                            Some(base + 3),
                            &self.finish,
                            state.particles.div_ceil(GROUP),
                        ),
                    ] {
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some(label),
                            timestamp_writes: timer.as_ref().map(|t| {
                                wgpu::ComputePassTimestampWrites {
                                    query_set: &t.queries,
                                    beginning_of_pass_write_index: start,
                                    end_of_pass_write_index: end,
                                }
                            }),
                        });
                        pass.set_bind_group(0, &state.group, &[]);
                        pass.set_pipeline(pipeline);
                        pass.dispatch_workgroups(workgroups, 1, 1);
                    }
                }
                let count = 4 * batch;
                let bytes = u64::from(count) * 8;
                if let Some(t) = &timer {
                    encoder.resolve_query_set(&t.queries, 0..count, &t.resolve, 0);
                    encoder.copy_buffer_to_buffer(&t.resolve, 0, &t.staging, 0, bytes);
                }
                self.submit(encoder)?;
                if let Some(t) = &mut timer {
                    let ticks = self.read::<u64>(&t.staging, bytes)?;
                    let ms = f64::from(self.queue.get_timestamp_period()) * 1e-6;
                    for q in ticks.as_chunks::<4>().0 {
                        t.step_ms.push(q[3].wrapping_sub(q[0]) as f64 * ms);
                        t.rebuild_ms.push(q[2].wrapping_sub(q[1]) as f64 * ms);
                    }
                }
                Ok(())
            })?;
            steps -= batch;
        }
        Ok(())
    }
}

#[test]
fn shader_matches_host_layout() {
    use wgpu::naga::{
        TypeInner,
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let module = wgsl::parse_str(WGSL).unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(WGSL)));
    let params = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("cfg"))
        .unwrap()
        .1;
    let TypeInner::Struct { span, .. } = module.types[params.ty].inner else {
        panic!()
    };
    assert_eq!(span as usize, size_of::<Params>());
    assert!(
        module
            .entry_points
            .iter()
            .all(|entry| entry.workgroup_size == [GROUP, 1, 1])
    );
}
