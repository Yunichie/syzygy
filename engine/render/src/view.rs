use crate::{DrawList, LensKind, uniform_layout, write_f32s};

const UNIFORM_BYTES: usize = 208;
const PANEL_TOP: usize = 37;

pub(crate) struct ViewUniforms {
    buffer: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
}

impl ViewUniforms {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (layout, bind_group) = uniform_layout(device, "view", &buffer);
        Self {
            buffer,
            layout,
            bind_group,
        }
    }

    pub(crate) fn write(
        &self,
        queue: &wgpu::Queue,
        width_px: u32,
        height_px: u32,
        pixels_per_dp: f32,
        draw: &DrawList,
        lift_px: u32,
    ) {
        let mut bytes = [0u8; UNIFORM_BYTES];
        let mut values = uniform_values(width_px, height_px, pixels_per_dp, draw);
        values[PANEL_TOP] -= lift_px as f32;
        write_f32s(&mut bytes, values);
        queue.write_buffer(&self.buffer, 0, &bytes);
    }

    pub(crate) fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub(crate) fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }
}

pub(crate) fn projection_scale([width_px, height_px]: [u32; 2], fov_rad: f32) -> [f32; 2] {
    let (width, height) = (width_px as f32, height_px as f32);
    let scale = 1.0 / (fov_rad / 4.0).tan();
    [
        scale * height.min(width) / width,
        scale * height.min(width) / height,
    ]
}

pub(crate) fn uniform_values(
    width_px: u32,
    height_px: u32,
    pixels_per_dp: f32,
    draw: &DrawList,
) -> [f32; 52] {
    let (width, height) = (width_px as f32, height_px as f32);
    let camera = &draw.camera;
    let projection_scale = projection_scale([width_px, height_px], camera.fov_rad);
    let m = &camera.view_from_icrs;
    let z = &camera.zenith_view;
    let beta = &draw.star_motion.earth_beta;
    let ground = &draw.ground_linear;
    let sky = &draw.sky_linear;
    let (sun, low) = draw
        .sun
        .map_or(([0.0; 3], -1.0), |sun| (sun.direction_view, sun.low));
    let panel = draw.lenses.iter().find(|lens| lens.kind == LensKind::Panel);
    let (panel_px, panel_alpha) = panel.map_or(([0.0; 4], 0.0), |lens| (lens.rect_px, lens.alpha));
    [
        width,
        height,
        pixels_per_dp,
        draw.grid,
        projection_scale[0],
        projection_scale[1],
        draw.atmosphere,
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
        draw.deep_sky_alpha,
        draw.deep_sky_limit_mag,
        draw.figure.map_or(-1.0, |figure| figure as f32),
        panel_alpha,
        panel_px[0],
        panel_px[1],
        panel_px[2],
        panel_px[3],
        sky[0],
        sky[1],
        sky[2],
        low,
        sun[0],
        sun[1],
        sun[2],
        draw.line_reach,
        draw.ground_level,
        draw.full_brightness_mag,
        0.0,
        0.0,
    ]
}
