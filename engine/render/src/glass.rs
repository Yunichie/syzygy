use crate::{
    DrawList, LensKind, MAX_LENSES, RenderError, begin_pass, create_pipeline, texture_group,
    texture_layout, uniform_layout, write_f32s,
};

pub(crate) const SKY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const UNIFORM_BYTES: usize = 32;
const LENS_BYTES: usize = 32;
const MIP_LEVELS: u32 = 4;

struct SkyTexture {
    levels: Vec<Level>,
    bind_group: wgpu::BindGroup,
    size_px: [u32; 2],
}

struct Level {
    target: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

pub(crate) struct GlassPipeline {
    copy: wgpu::RenderPipeline,
    soften: wgpu::RenderPipeline,
    lens: wgpu::RenderPipeline,
    lenses: wgpu::Buffer,
    lens_count: u32,
    uniforms: wgpu::Buffer,
    uniform_group: wgpu::BindGroup,
    sky_layout: wgpu::BindGroupLayout,
    sky: SkyTexture,
    encode_srgb: bool,
}

impl GlassPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size_px: [u32; 2],
    ) -> Self {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (uniform_layout, uniform_group) = uniform_layout(device, "glass", &uniforms);
        let sky_layout = texture_layout(device, "sky");
        let layouts = [Some(&uniform_layout), Some(&sky_layout)];
        let instances = [Some(wgpu::VertexBufferLayout {
            array_stride: LENS_BYTES as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x4, 1 => Float32, 2 => Float32, 3 => Float32, 4 => Float32
            ],
        })];
        let copy = create_pipeline(
            device,
            "glass",
            &layouts,
            concat!(include_str!("glass.wgsl"), include_str!("copy.wgsl")),
            &[],
            format.into(),
        );
        let soften = create_pipeline(
            device,
            "soften",
            &layouts,
            concat!(include_str!("glass.wgsl"), include_str!("soften.wgsl")),
            &instances,
            SKY_FORMAT.into(),
        );
        let lens = create_pipeline(
            device,
            "lens",
            &layouts,
            concat!(include_str!("glass.wgsl"), include_str!("lens.wgsl")),
            &instances,
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let lenses = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lenses"),
            size: (MAX_LENSES * LENS_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            copy,
            soften,
            lens,
            lenses,
            lens_count: 0,
            uniforms,
            uniform_group,
            sky: sky_texture(device, &sky_layout, size_px),
            sky_layout,
            encode_srgb: !format.has_srgb_suffix(),
        }
    }

    pub(crate) fn resize(&mut self, device: &wgpu::Device, size_px: [u32; 2]) {
        self.sky = sky_texture(device, &self.sky_layout, size_px);
    }

    pub(crate) fn sky(&self) -> &wgpu::TextureView {
        &self.sky.levels[0].target
    }

    pub(crate) fn write(
        &mut self,
        queue: &wgpu::Queue,
        pixels_per_dp: f32,
        draw: &DrawList,
    ) -> Result<(), RenderError> {
        let count = u32::try_from(draw.lenses.len())
            .ok()
            .filter(|&count| count as usize <= MAX_LENSES)
            .ok_or_else(|| RenderError::InvalidArgument {
                reason: format!("at most {MAX_LENSES} lenses, got {}", draw.lenses.len()),
            })?;
        let mut lenses = [0; MAX_LENSES * LENS_BYTES];
        for (bytes, lens) in lenses
            .as_chunks_mut::<LENS_BYTES>()
            .0
            .iter_mut()
            .zip(&draw.lenses)
        {
            let kind = match lens.kind {
                LensKind::Bar => 0.0,
                LensKind::Panel => 1.0,
                LensKind::Ring => 2.0,
            };
            let shape = [lens.radius_px, lens.edge_dp, lens.alpha, kind];
            write_f32s(bytes, lens.rect_px.into_iter().chain(shape));
        }
        queue.write_buffer(&self.lenses, 0, &lenses);
        self.lens_count = count;

        let [width_px, height_px] = self.sky.size_px.map(|size| size as f32);
        let [solid, night, encode_srgb] =
            [draw.glass_solid, draw.night, self.encode_srgb].map(f32::from);
        let values = [
            width_px,
            height_px,
            pixels_per_dp,
            draw.glass_shade,
            solid,
            night,
            encode_srgb,
            draw.glass_frost,
        ];
        let mut bytes = [0; UNIFORM_BYTES];
        write_f32s(&mut bytes, values);
        queue.write_buffer(&self.uniforms, 0, &bytes);
        Ok(())
    }

    pub(crate) fn soften(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.lens_count == 0 {
            return;
        }
        for pair in self.sky.levels.windows(2) {
            let [sharper, softer] = pair else { continue };
            let mut pass = begin_pass(encoder, &softer.target, wgpu::Color::BLACK);
            pass.set_pipeline(&self.soften);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, &sharper.bind_group, &[]);
            pass.set_vertex_buffer(0, self.lenses.slice(..));
            pass.draw(0..4, 0..self.lens_count);
        }
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.uniform_group, &[]);
        pass.set_bind_group(1, &self.sky.bind_group, &[]);
        pass.set_pipeline(&self.copy);
        pass.draw(0..3, 0..1);
        if self.lens_count > 0 {
            pass.set_pipeline(&self.lens);
            pass.set_vertex_buffer(0, self.lenses.slice(..));
            pass.draw(0..4, 0..self.lens_count);
        }
    }
}

fn sky_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [width, height]: [u32; 2],
) -> SkyTexture {
    let mip_level_count = MIP_LEVELS.min(width.min(height).ilog2() + 1);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sky"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SKY_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let group = |view: &wgpu::TextureView| {
        texture_group(device, "sky", layout, view, wgpu::AddressMode::ClampToEdge)
    };
    SkyTexture {
        levels: (0..mip_level_count)
            .map(|base_mip_level| {
                let target = texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level,
                    mip_level_count: Some(1),
                    ..wgpu::TextureViewDescriptor::default()
                });
                Level {
                    bind_group: group(&target),
                    target,
                }
            })
            .collect(),
        bind_group: group(&texture.create_view(&wgpu::TextureViewDescriptor::default())),
        size_px: [width, height],
    }
}
