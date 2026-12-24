use crate::{ArcInstance, MAX_ARCS, RenderError, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 64;
const VERTICES: u32 = 194;

fn instance_values(arc: &ArcInstance) -> [f32; 16] {
    let ([a, b, c], [d, e, f], [g, h, i]) = (arc.centre, arc.cosine, arc.sine);
    let refracted = if arc.refracted { 1.0 } else { 0.0 };
    [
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
    ]
}

pub(crate) struct ArcsPipeline {
    pipeline: wgpu::RenderPipeline,
    arcs: wgpu::Buffer,
    arc_count: u32,
}

impl ArcsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let arcs = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("arcs"),
            size: (MAX_ARCS * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(
            device,
            "arcs",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("arcs.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x3,
                    2 => Float32x3,
                    3 => Float32,
                    4 => Float32x3,
                    5 => Float32,
                    6 => Float32,
                    7 => Float32,
                ],
            })],
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        Self {
            pipeline,
            arcs,
            arc_count: 0,
        }
    }

    pub(crate) fn write(
        &mut self,
        queue: &wgpu::Queue,
        arcs: &[ArcInstance],
    ) -> Result<(), RenderError> {
        let count = u32::try_from(arcs.len())
            .ok()
            .filter(|_| arcs.len() <= MAX_ARCS)
            .ok_or_else(|| RenderError::InvalidArgument {
                reason: format!("too many arcs: {}, at most {MAX_ARCS}", arcs.len()),
            })?;
        if count > 0 {
            let mut bytes = [0; MAX_ARCS * INSTANCE_BYTES];
            write_f32s(&mut bytes, arcs.iter().flat_map(instance_values));
            queue.write_buffer(&self.arcs, 0, &bytes);
        }
        self.arc_count = count;
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        if self.arc_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_vertex_buffer(0, self.arcs.slice(..));
        pass.draw(0..VERTICES, 0..self.arc_count);
    }
}
