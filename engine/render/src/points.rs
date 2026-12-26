use wgpu::util::DeviceExt;

use crate::{ADDED, MAX_BODIES, PointInstance, RenderError, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 44;

pub(crate) fn instance_bytes(point: &PointInstance) -> [u8; INSTANCE_BYTES] {
    let mut bytes = [0; INSTANCE_BYTES];
    write_f32s(
        &mut bytes,
        [
            point.direction[0],
            point.direction[1],
            point.direction[2],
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
    stars: Points,
    faint: Points,
    faint_version: u32,
    bodies: Points,
}

struct Points {
    buffer: wgpu::Buffer,
    count: u32,
}

impl Points {
    fn new(device: &wgpu::Device, points: &[PointInstance]) -> Result<Self, RenderError> {
        let bytes: Vec<u8> = points.iter().flat_map(instance_bytes).collect();
        Ok(Self {
            buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("points"),
                contents: &bytes,
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count: count(points)?,
        })
    }
}

fn count(points: &[PointInstance]) -> Result<u32, RenderError> {
    u32::try_from(points.len()).map_err(|_| RenderError::InvalidArgument {
        reason: format!("too many points: {}", points.len()),
    })
}

impl PointsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        points: &[PointInstance],
    ) -> Result<Self, RenderError> {
        let stars = Points::new(device, points)?;
        let bodies = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bodies"),
            size: (MAX_BODIES * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(
            device,
            "points",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("points.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x3,
                    2 => Float32x3,
                    3 => Float32,
                    4 => Float32,
                ],
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(ADDED),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Ok(Self {
            pipeline,
            stars,
            faint: Points::new(device, &[])?,
            faint_version: 0,
            bodies: Points {
                buffer: bodies,
                count: 0,
            },
        })
    }

    pub(crate) fn set_stars(
        &mut self,
        device: &wgpu::Device,
        stars: &[PointInstance],
    ) -> Result<(), RenderError> {
        self.stars = Points::new(device, stars)?;
        Ok(())
    }

    pub(crate) fn write_bodies(
        &mut self,
        queue: &wgpu::Queue,
        bodies: &[PointInstance],
    ) -> Result<(), RenderError> {
        let bytes = body_bytes(bodies)?;
        self.bodies.count = count(bodies)?;
        queue.write_buffer(&self.bodies.buffer, 0, &bytes);
        Ok(())
    }

    pub(crate) fn write_faint(
        &mut self,
        device: &wgpu::Device,
        points: &[PointInstance],
        version: u32,
    ) -> Result<(), RenderError> {
        if self.faint_version != version {
            self.faint = Points::new(device, points)?;
            self.faint_version = version;
        }
        Ok(())
    }

    pub(crate) fn draw_stars(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        self.draw(pass, view, &self.stars);
    }

    pub(crate) fn draw_faint(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        self.draw(pass, view, &self.faint);
    }

    pub(crate) fn draw_bodies(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        self.draw(pass, view, &self.bodies);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup, points: &Points) {
        if points.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, view, &[]);
            pass.set_vertex_buffer(0, points.buffer.slice(..));
            pass.draw(0..4, 0..points.count);
        }
    }
}
