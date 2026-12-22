use crate::create_pipeline;

pub(crate) struct GroundPipeline {
    pipeline: wgpu::RenderPipeline,
}

impl GroundPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let pipeline = create_pipeline(
            device,
            "ground",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("ground.wgsl")),
            &[],
            wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self { pipeline }
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.draw(0..3, 0..1);
    }
}
