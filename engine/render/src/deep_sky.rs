use wgpu::util::DeviceExt;

use crate::{ADDED, DeepSkyInstance, DeepSkyShape, RenderError, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 56;

fn instance_bytes(object: &DeepSkyInstance) -> [u8; INSTANCE_BYTES] {
    let mut bytes = [0; INSTANCE_BYTES];
    let shape = match object.shape {
        DeepSkyShape::Glow => 0.0,
        DeepSkyShape::OpenCluster => 1.0,
        DeepSkyShape::GlobularCluster => 2.0,
    };
    write_f32s(
        &mut bytes,
        [
            object.direction,
            object.major,
            object.minor,
            object.color_linear,
        ]
        .into_iter()
        .flatten()
        .chain([object.display_mag, shape]),
    );
    bytes
}

pub(crate) struct DeepSkyPipeline {
    pipeline: wgpu::RenderPipeline,
    instances: wgpu::Buffer,
    instance_count: usize,
}

impl DeepSkyPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        objects: &[DeepSkyInstance],
    ) -> Self {
        let bytes: Vec<u8> = objects.iter().flat_map(instance_bytes).collect();
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("deep sky"),
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let pipeline = create_pipeline(
            device,
            "deep sky",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("deep_sky.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x3,
                    2 => Float32x3,
                    3 => Float32x3,
                    4 => Float32,
                    5 => Float32,
                ],
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(ADDED),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self {
            pipeline,
            instances,
            instance_count: objects.len(),
        }
    }

    pub(crate) fn check(&self, count: u32) -> Result<(), RenderError> {
        if count as usize > self.instance_count {
            return Err(RenderError::InvalidArgument {
                reason: format!(
                    "{count} deep-sky objects to draw, only {} uploaded",
                    self.instance_count
                ),
            });
        }
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup, count: u32) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..4, 0..count);
    }
}
