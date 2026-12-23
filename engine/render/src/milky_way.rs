use crate::{ADDED, create_pipeline};

pub(crate) struct MilkyWayPipeline {
    pipeline: wgpu::RenderPipeline,
}

impl MilkyWayPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        map_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let pipeline = create_pipeline(
            device,
            "milky way",
            &[Some(view_layout), Some(map_layout)],
            concat!(include_str!("view.wgsl"), include_str!("milky_way.wgsl")),
            &[],
            wgpu::ColorTargetState {
                format,
                blend: Some(ADDED),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self { pipeline }
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &wgpu::BindGroup,
        map: &wgpu::BindGroup,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_bind_group(1, map, &[]);
        pass.draw(0..3, 0..1);
    }
}
