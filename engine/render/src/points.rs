use wgpu::util::DeviceExt;

use crate::{Camera, MAX_BODIES, PointInstance, RenderError};

const UNIFORM_BYTES: usize = 80;
const INSTANCE_BYTES: usize = 28;

fn instance_values(point: &PointInstance) -> [f32; 7] {
    [
        point.direction[0],
        point.direction[1],
        point.direction[2],
        point.size_dp,
        point.color_linear[0],
        point.color_linear[1],
        point.color_linear[2],
    ]
}

pub(crate) fn body_bytes(
    bodies: &[PointInstance],
) -> Result<[u8; MAX_BODIES * INSTANCE_BYTES], RenderError> {
    if bodies.len() > MAX_BODIES {
        return Err(RenderError::InvalidArgument {
            reason: format!("too many bodies: {}, at most {MAX_BODIES}", bodies.len()),
        });
    }
    let mut bytes = [0; MAX_BODIES * INSTANCE_BYTES];
    let values = bodies.iter().flat_map(instance_values);
    for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
    Ok(bytes)
}

pub(crate) struct PointsPipeline {
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    instance_count: u32,
    bodies: wgpu::Buffer,
    body_count: u32,
    encode_srgb: bool,
}

impl PointsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        points: &[PointInstance],
    ) -> Result<Self, RenderError> {
        let instance_count =
            u32::try_from(points.len()).map_err(|_| RenderError::InvalidArgument {
                reason: format!("too many points: {}", points.len()),
            })?;
        let instance_bytes: Vec<u8> = points
            .iter()
            .flat_map(instance_values)
            .flat_map(f32::to_ne_bytes)
            .collect();
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("points"),
            contents: &instance_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let bodies = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bodies"),
            size: (MAX_BODIES * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("points view"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("points view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("points view"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("points"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("points"),
            source: wgpu::ShaderSource::Wgsl(include_str!("points.wgsl").into()),
        });
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("points"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32,
                        2 => Float32x3,
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: additive,
                        alpha: additive,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            pipeline,
            uniforms,
            bind_group,
            instances,
            instance_count,
            bodies,
            body_count: 0,
            encode_srgb: !format.is_srgb(),
        })
    }

    pub(crate) fn write_bodies(
        &mut self,
        queue: &wgpu::Queue,
        bodies: &[PointInstance],
    ) -> Result<(), RenderError> {
        let bytes = body_bytes(bodies)?;
        self.body_count =
            u32::try_from(bodies.len()).map_err(|_| RenderError::InvalidArgument {
                reason: format!("too many bodies: {}", bodies.len()),
            })?;
        queue.write_buffer(&self.bodies, 0, &bytes);
        Ok(())
    }

    pub(crate) fn write_uniforms(
        &self,
        queue: &wgpu::Queue,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        camera: &Camera,
    ) {
        let mut bytes = [0u8; UNIFORM_BYTES];
        let encode_srgb = if self.encode_srgb { 1.0 } else { 0.0 };
        let (width, height) = (width_px as f32, height_px as f32);
        let scale = 1.0 / (camera.fov_rad / 4.0).tan();
        let projection_scale = [
            scale * height.min(width) / width,
            scale * height.min(width) / height,
        ];
        let m = &camera.world_to_view;
        let values = [
            width,
            height,
            pixels_per_dp,
            encode_srgb,
            projection_scale[0],
            projection_scale[1],
            0.0,
            0.0,
            m[0][0],
            m[1][0],
            m[2][0],
            0.0,
            m[0][1],
            m[1][1],
            m[2][1],
            0.0,
            m[0][2],
            m[1][2],
            m[2][2],
            0.0,
        ];
        for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
            chunk.copy_from_slice(&value.to_ne_bytes());
        }
        queue.write_buffer(&self.uniforms, 0, &bytes);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        for (buffer, count) in [
            (&self.instances, self.instance_count),
            (&self.bodies, self.body_count),
        ] {
            if count > 0 {
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..4, 0..count);
            }
        }
    }
}
