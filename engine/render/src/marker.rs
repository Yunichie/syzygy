use crate::{MarkerInstance, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 28;

pub(crate) struct MarkerPipeline {
    pipeline: wgpu::RenderPipeline,
    marker: wgpu::Buffer,
}

impl MarkerPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let marker = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("marker"),
            size: INSTANCE_BYTES as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(
            device,
            "marker",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("marker.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x3],
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self { pipeline, marker }
    }

    pub(crate) fn write(&self, queue: &wgpu::Queue, marker: &MarkerInstance) {
        let mut bytes = [0; INSTANCE_BYTES];
        let values = marker
            .direction
            .into_iter()
            .chain([marker.radius_dp])
            .chain(marker.color_linear);
        write_f32s(&mut bytes, values);
        queue.write_buffer(&self.marker, 0, &bytes);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_vertex_buffer(0, self.marker.slice(..));
        pass.draw(0..4, 0..1);
    }
}
