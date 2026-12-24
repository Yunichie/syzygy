use crate::{DrawList, create_pipeline, texture_group, texture_layout, uniform_layout, write_f32s};

pub(crate) const SKY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const UNIFORM_BYTES: usize = 16;

struct SkyTexture {
    target: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

pub(crate) struct GlassPipeline {
    copy: wgpu::RenderPipeline,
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
        let copy = create_pipeline(
            device,
            "glass",
            &[Some(&uniform_layout), Some(&sky_layout)],
            include_str!("glass.wgsl"),
            &[],
            format.into(),
        );
        Self {
            copy,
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
        &self.sky.target
    }

    pub(crate) fn write(&self, queue: &wgpu::Queue, draw: &DrawList) {
        let mut bytes = [0; UNIFORM_BYTES];
        write_f32s(&mut bytes, [draw.night, self.encode_srgb].map(f32::from));
        queue.write_buffer(&self.uniforms, 0, &bytes);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.uniform_group, &[]);
        pass.set_bind_group(1, &self.sky.bind_group, &[]);
        pass.set_pipeline(&self.copy);
        pass.draw(0..3, 0..1);
    }
}

fn sky_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [width, height]: [u32; 2],
) -> SkyTexture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sky"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SKY_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    SkyTexture {
        target: texture.create_view(&wgpu::TextureViewDescriptor::default()),
        bind_group: texture_group(
            device,
            "sky",
            layout,
            &texture,
            wgpu::AddressMode::ClampToEdge,
        ),
    }
}
