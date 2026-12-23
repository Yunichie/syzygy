use crate::{DiscInstance, MAX_DISCS, RenderError, Shading, create_pipeline, write_f32s};

const INSTANCE_BYTES: usize = 128;

fn instance_bytes(disc: &DiscInstance, sky_linear: [f32; 3]) -> [u8; INSTANCE_BYTES] {
    let shading = match disc.shading {
        Shading::Glowing => 0.0,
        Shading::Airless => 1.0,
        Shading::Cloudy => 2.0,
    };
    let mut bytes = [0; INSTANCE_BYTES];
    write_f32s(
        &mut bytes,
        [disc.centre_px, disc.right_px, disc.up_px]
            .into_iter()
            .flatten()
            .chain(disc.body_from_disc.into_iter().flatten())
            .chain([disc.axis_ratio])
            .chain(disc.sun_body)
            .chain(disc.lit_linear)
            .chain(disc.night_linear)
            .chain(sky_linear)
            .chain([disc.alpha, shading]),
    );
    bytes
}

pub(crate) struct DiscsPipeline {
    pipeline: wgpu::RenderPipeline,
    discs: wgpu::Buffer,
    count: u32,
}

impl DiscsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let discs = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("discs"),
            size: (MAX_DISCS * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(
            device,
            "discs",
            &[Some(view_layout)],
            concat!(include_str!("view.wgsl"), include_str!("discs.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x2,
                    1 => Float32x2,
                    2 => Float32x2,
                    3 => Float32x3,
                    4 => Float32x3,
                    5 => Float32x3,
                    6 => Float32,
                    7 => Float32x3,
                    8 => Float32x3,
                    9 => Float32x3,
                    10 => Float32x3,
                    11 => Float32,
                    12 => Float32,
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
            discs,
            count: 0,
        }
    }

    pub(crate) fn write(
        &mut self,
        queue: &wgpu::Queue,
        discs: &[DiscInstance],
        sky_linear: [f32; 3],
    ) -> Result<(), RenderError> {
        let count = u32::try_from(discs.len())
            .ok()
            .filter(|_| discs.len() <= MAX_DISCS)
            .ok_or_else(|| RenderError::InvalidArgument {
                reason: format!("too many discs: {}, at most {MAX_DISCS}", discs.len()),
            })?;
        let mut bytes = [0; MAX_DISCS * INSTANCE_BYTES];
        for (chunk, disc) in bytes.as_chunks_mut().0.iter_mut().zip(discs) {
            *chunk = instance_bytes(disc, sky_linear);
        }
        queue.write_buffer(&self.discs, 0, &bytes);
        self.count = count;
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, view, &[]);
            pass.set_vertex_buffer(0, self.discs.slice(..));
            pass.draw(0..4, 0..self.count);
        }
    }
}
