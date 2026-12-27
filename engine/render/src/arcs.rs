use crate::frame::{FrameInstances, count_up_to};
use crate::{ArcInstance, MAX_ARCS, Pipeline, RenderError, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 64;
const VERTICES: u32 = 194;

pub(crate) const MOST_BYTES: usize = MAX_ARCS * INSTANCE_BYTES;

fn instance_bytes(arc: &ArcInstance) -> [u8; INSTANCE_BYTES] {
    let ([a, b, c], [d, e, f], [g, h, i]) = (arc.centre, arc.cosine, arc.sine);
    let refracted = if arc.refracted { 1.0 } else { 0.0 };
    let mut bytes = [0; INSTANCE_BYTES];
    let values = [
        a,
        b,
        c,
        d,
        e,
        f,
        g,
        h,
        i,
        arc.half_span_rad,
        arc.dashes_per_rad,
        arc.first_dash,
        arc.dash_share,
        arc.alpha,
        arc.half_width_dp,
        refracted,
    ];
    write_f32s(&mut bytes, values);
    bytes
}

pub(crate) struct ArcsPipeline {
    pipeline: Pipeline,
    frame: wgpu::Buffer,
    first_byte: u64,
    arc_count: u32,
}

impl ArcsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
    ) -> Self {
        let pipeline = create_pipeline(
            device,
            "arcs",
            &[Some(view_layout)],
            shader!("view"; "arcs"),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &const {
                    wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x3,
                        2 => Float32x3,
                        3 => Float32,
                        4 => Float32x3,
                        5 => Float32,
                        6 => Float32,
                        7 => Float32,
                    ]
                },
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self {
            pipeline,
            frame: frame.clone(),
            first_byte: 0,
            arc_count: 0,
        }
    }

    pub(crate) fn write(
        &mut self,
        frame: &mut FrameInstances,
        arcs: &[ArcInstance],
    ) -> Result<(), RenderError> {
        self.arc_count = count_up_to(MAX_ARCS, "arcs", arcs.len())?;
        self.first_byte = frame.push(arcs.iter().map(instance_bytes));
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        if self.arc_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_vertex_buffer(0, self.frame.slice(self.first_byte..));
        pass.draw(0..VERTICES, 0..self.arc_count);
    }
}
