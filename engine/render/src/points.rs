use wgpu::util::DeviceExt;

use crate::{MAX_BODIES, PointInstance, RenderError, write_f32s};

const INSTANCE_BYTES: usize = 48;

pub(crate) fn instance_bytes(point: &PointInstance) -> [u8; INSTANCE_BYTES] {
    let mut bytes = [0; INSTANCE_BYTES];
    write_f32s(
        &mut bytes,
        [
            point.direction[0],
            point.direction[1],
            point.direction[2],
            point.size_dp,
            point.color_linear[0],
            point.color_linear[1],
            point.color_linear[2],
            point.motion_rad_per_year[0],
            point.motion_rad_per_year[1],
            point.motion_rad_per_year[2],
            if point.moves { 1.0 } else { 0.0 },
            point.v_mag,
        ],
    );
    bytes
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
    for (chunk, body) in bytes.as_chunks_mut().0.iter_mut().zip(bodies) {
        *chunk = instance_bytes(body);
    }
    Ok(bytes)
}

pub(crate) struct PointsPipeline {
    pipeline: wgpu::RenderPipeline,
    instances: wgpu::Buffer,
    instance_count: u32,
    bodies: wgpu::Buffer,
    body_count: u32,
}

impl PointsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        points: &[PointInstance],
    ) -> Result<Self, RenderError> {
        let instance_count =
            u32::try_from(points.len()).map_err(|_| RenderError::InvalidArgument {
                reason: format!("too many points: {}", points.len()),
            })?;
        let bytes: Vec<u8> = points.iter().flat_map(instance_bytes).collect();
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("points"),
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let bodies = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bodies"),
            size: (MAX_BODIES * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("points"),
            bind_group_layouts: &[Some(view_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("points"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("view.wgsl"), include_str!("points.wgsl")).into(),
            ),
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
                        3 => Float32x3,
                        4 => Float32,
                        5 => Float32,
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
            instances,
            instance_count,
            bodies,
            body_count: 0,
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

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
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
