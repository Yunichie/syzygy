use crate::{Camera, StarMotion, write_f32s};

const UNIFORM_BYTES: usize = 112;

pub(crate) struct ViewUniforms {
    buffer: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    encode_srgb: bool,
}

impl ViewUniforms {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self {
            buffer,
            layout,
            bind_group,
            encode_srgb: !format.is_srgb(),
        }
    }

    pub(crate) fn write(
        &self,
        queue: &wgpu::Queue,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        camera: &Camera,
        star_motion: StarMotion,
    ) {
        let mut bytes = [0u8; UNIFORM_BYTES];
        write_f32s(
            &mut bytes,
            uniform_values(
                width_px,
                height_px,
                pixels_per_dp,
                self.encode_srgb,
                camera,
                star_motion,
            ),
        );
        queue.write_buffer(&self.buffer, 0, &bytes);
    }

    pub(crate) fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub(crate) fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }
}

pub(crate) fn uniform_values(
    width_px: u32,
    height_px: u32,
    pixels_per_dp: f32,
    encode_srgb: bool,
    camera: &Camera,
    star_motion: StarMotion,
) -> [f32; 28] {
    let encode_srgb = if encode_srgb { 1.0 } else { 0.0 };
    let (width, height) = (width_px as f32, height_px as f32);
    let scale = 1.0 / (camera.fov_rad / 4.0).tan();
    let projection_scale = [
        scale * height.min(width) / width,
        scale * height.min(width) / height,
    ];
    let m = &camera.world_to_view;
    let z = &camera.zenith_view;
    let beta = &star_motion.earth_beta;
    [
        width,
        height,
        pixels_per_dp,
        encode_srgb,
        projection_scale[0],
        projection_scale[1],
        0.0,
        0.0,
        m[0][0],
        m[1][0],
        m[2][0],
        0.0,
        m[0][1],
        m[1][1],
        m[2][1],
        0.0,
        m[0][2],
        m[1][2],
        m[2][2],
        0.0,
        z[0],
        z[1],
        z[2],
        0.0,
        beta[0],
        beta[1],
        beta[2],
        star_motion.years,
    ]
}
