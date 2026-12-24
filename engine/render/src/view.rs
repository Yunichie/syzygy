use crate::{DrawList, write_f32s};

const UNIFORM_BYTES: usize = 144;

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
            encode_srgb: !format.has_srgb_suffix(),
        }
    }

    pub(crate) fn write(
        &self,
        queue: &wgpu::Queue,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        draw: &DrawList,
    ) {
        let mut bytes = [0u8; UNIFORM_BYTES];
        write_f32s(
            &mut bytes,
            uniform_values(width_px, height_px, pixels_per_dp, self.encode_srgb, draw),
        );
        queue.write_buffer(&self.buffer, 0, &bytes);
    }

    pub(crate) fn clear_color(&self, draw: &DrawList) -> wgpu::Color {
        clear_color(draw.sky_linear, draw.night, self.encode_srgb)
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
    draw: &DrawList,
) -> [f32; 36] {
    let encode_srgb = if encode_srgb { 1.0 } else { 0.0 };
    let (width, height) = (width_px as f32, height_px as f32);
    let camera = &draw.camera;
    let scale = 1.0 / (camera.fov_rad / 4.0).tan();
    let projection_scale = [
        scale * height.min(width) / width,
        scale * height.min(width) / height,
    ];
    let m = &camera.view_from_icrs;
    let z = &camera.zenith_view;
    let beta = &draw.star_motion.earth_beta;
    let ground = &draw.ground_linear;
    [
        width,
        height,
        pixels_per_dp,
        encode_srgb,
        projection_scale[0],
        projection_scale[1],
        if draw.atmosphere { 1.0 } else { 0.0 },
        draw.line_alpha,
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
        draw.milky_way_alpha,
        beta[0],
        beta[1],
        beta[2],
        draw.star_motion.years,
        ground[0],
        ground[1],
        ground[2],
        draw.limit_mag,
        if draw.night { 1.0 } else { 0.0 },
        draw.deep_sky_alpha,
        draw.deep_sky_limit_mag,
        0.0,
    ]
}

pub(crate) fn clear_color(sky_linear: [f32; 3], night: bool, encode_srgb: bool) -> wgpu::Color {
    let [r, g, b] = sky_linear.map(f64::from);
    let shown = if night {
        [0.2126 * r + 0.7152 * g + 0.0722 * b, 0.0, 0.0]
    } else {
        [r, g, b]
    };
    let [r, g, b] = shown.map(|linear| {
        if !encode_srgb {
            linear
        } else if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        }
    });
    wgpu::Color { r, g, b, a: 1.0 }
}
