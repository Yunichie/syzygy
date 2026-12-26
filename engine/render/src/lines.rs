use wgpu::util::DeviceExt;

use crate::{LineInstance, RenderError, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 52;
const VERTICES: u32 = 34;

fn instance_bytes(line: &LineInstance) -> [u8; INSTANCE_BYTES] {
    let mut bytes = [0; INSTANCE_BYTES];
    write_f32s(
        &mut bytes,
        [
            line.from,
            line.from_motion_rad_per_year,
            line.to,
            line.to_motion_rad_per_year,
        ]
        .into_iter()
        .flatten()
        .chain([line.constellation as f32]),
    );
    bytes
}

pub(crate) struct LinesPipeline {
    pipeline: wgpu::RenderPipeline,
    instances: wgpu::Buffer,
    instance_count: u32,
}

fn upload(
    device: &wgpu::Device,
    lines: &[LineInstance],
) -> Result<(wgpu::Buffer, u32), RenderError> {
    let count = u32::try_from(lines.len()).map_err(|_| RenderError::InvalidArgument {
        reason: format!("too many lines: {}", lines.len()),
    })?;
    let bytes: Vec<u8> = lines.iter().flat_map(instance_bytes).collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("lines"),
        contents: &bytes,
        usage: wgpu::BufferUsages::VERTEX,
    });
    Ok((buffer, count))
}

impl LinesPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        lines: &[LineInstance],
    ) -> Result<Self, RenderError> {
        let (instances, instance_count) = upload(device, lines)?;
        let pipeline = create_pipeline(
            device,
            "lines",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("lines.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x3,
                    2 => Float32x3,
                    3 => Float32x3,
                    4 => Float32,
                ],
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Ok(Self {
            pipeline,
            instances,
            instance_count,
        })
    }

    pub(crate) fn set_lines(
        &mut self,
        device: &wgpu::Device,
        lines: &[LineInstance],
    ) -> Result<(), RenderError> {
        (self.instances, self.instance_count) = upload(device, lines)?;
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        if self.instance_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..VERTICES, 0..self.instance_count);
    }
}
