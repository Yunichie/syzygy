use std::ops::Range;

use crate::{
    DrawList, LensInstance, LensKind, MAX_LENSES, Pipeline, RenderError, begin_pass,
    create_pipeline, ground::row, texture_group, texture_layout, uniform_layout, write_f32s,
};

const UNIFORM_BYTES: usize = 48;
const LENS_BYTES: usize = 44;
const MIP_LEVELS: u32 = 4;
const COARSEST_TEXEL_PX: u32 = 1 << (MIP_LEVELS - 1);
const HEIGHT_STEP_PX: u32 = 256;
const BAR_BLUR: f32 = 0.85;
const PANEL_BLUR: f32 = 1.9;
const RING_REACH_PX: f32 = 2.0;

pub(crate) fn sky_format(surface: wgpu::TextureFormat) -> wgpu::TextureFormat {
    if surface.has_srgb_suffix() {
        surface
    } else {
        wgpu::TextureFormat::Rgba8UnormSrgb
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Band {
    pub(crate) rows: Range<u32>,
    pub(crate) lift_px: u32,
}

struct Reading {
    level: f32,
    reach_px: f32,
    rows: Range<u32>,
}

impl Reading {
    fn new(lens: &LensInstance, pixels_per_dp: f32, height_px: u32) -> Self {
        let blur = match lens.kind {
            LensKind::Bar => Some(BAR_BLUR),
            LensKind::Panel => Some(PANEL_BLUR),
            LensKind::Ring => None,
        };
        let level = blur.map_or(0.0, |blur| {
            (blur * lens.alpha + (pixels_per_dp / 2.4).log2()).max(1.0)
        });
        let reach_px = if level > 0.0 {
            0.8 * level.exp2() + 2.0 * level.ceil().exp2()
        } else {
            RING_REACH_PX
        };
        let [_, top, _, height] = lens.rect_px;
        let first = row(f64::from(top - reach_px), height_px);
        let end = row(f64::from(top + height + reach_px).ceil(), height_px);
        Self {
            level,
            reach_px,
            rows: first / COARSEST_TEXEL_PX * COARSEST_TEXEL_PX
                ..end.next_multiple_of(COARSEST_TEXEL_PX).min(height_px),
        }
    }
}

fn split(rows: &mut [Range<u32>], height_px: u32) -> [Range<u32>; 2] {
    let kept = |[upper, lower]: &[Range<u32>; 2]| upper.len() + lower.len();
    rows.sort_unstable_by_key(|rows| rows.start);
    let first = rows.first().map_or(height_px, |rows| rows.start);
    let mut best = [0..0, first..height_px];
    let mut end = first;
    for (index, each) in rows.iter().enumerate() {
        end = end.max(each.end);
        let next = rows.get(index + 1).map_or(height_px, |rows| rows.start);
        let halves = [first..end, next..height_px];
        if kept(&halves) < kept(&best) {
            best = halves;
        }
    }
    best
}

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
    copy: Pipeline,
    soften: Pipeline,
    lens: Pipeline,
    lenses: wgpu::Buffer,
    lens_count: u32,
    uniforms: wgpu::Buffer,
    uniform_group: wgpu::BindGroup,
    sky_layout: wgpu::BindGroupLayout,
    sky_format: wgpu::TextureFormat,
    sky: SkyTexture,
    bands: [Band; 2],
    blur_level: f32,
    screen_px: [u32; 2],
    is_copied: bool,
    encode_srgb: bool,
}

impl GlassPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        screen_px: [u32; 2],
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
            attributes: &const {
                wgpu::vertex_attr_array![
                    0 => Float32x4,
                    1 => Float32,
                    2 => Float32,
                    3 => Float32,
                    4 => Float32,
                    5 => Float32,
                    6 => Float32,
                    7 => Float32,
                ]
            },
        })];
        let copy = create_pipeline(
            device,
            "glass",
            &layouts,
            shader!("glass"; "copy"),
            &[],
            format.into(),
        );
        let soften = create_pipeline(
            device,
            "soften",
            &layouts,
            shader!("glass"; "soften"),
            &instances,
            sky_format(format).into(),
        );
        let lens = create_pipeline(
            device,
            "lens",
            &layouts,
            shader!("glass"; "lens"),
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
            sky: sky_texture(device, &sky_layout, sky_format(format), [1, 1]),
            sky_layout,
            sky_format: sky_format(format),
            bands: [Band::default(), Band::default()],
            blur_level: 0.0,
            screen_px,
            is_copied: false,
            encode_srgb: !format.has_srgb_suffix(),
        }
    }

    pub(crate) fn screen_px(&self) -> [u32; 2] {
        self.screen_px
    }

    pub(crate) fn resize(&mut self, device: &wgpu::Device, screen_px: [u32; 2]) {
        self.sky = sky_texture(device, &self.sky_layout, self.sky_format, [1, 1]);
        self.screen_px = screen_px;
    }

    pub(crate) fn sky(&self) -> &wgpu::TextureView {
        &self.sky.levels[0].target
    }

    pub(crate) fn bands(&self) -> &[Band; 2] {
        &self.bands
    }

    pub(crate) fn is_copied(&self) -> bool {
        self.is_copied
    }

    fn keep(&mut self, device: &wgpu::Device, rows: &mut [Range<u32>]) {
        let [width_px, height_px] = self.screen_px;
        let [upper, lower] = split(rows, height_px);
        let kept_px = upper.end - upper.start + lower.end - lower.start;
        let spare_steps = (height_px - kept_px) / HEIGHT_STEP_PX;
        self.is_copied = kept_px > 0 && spare_steps == 0;
        let coarsest_texel_px = self.blur_level.ceil().exp2();
        let halves_evenly = height_px as f32 % coarsest_texel_px == 0.0;
        let steps = if halves_evenly { spare_steps } else { 0 };
        let wanted_px = if kept_px > 0 {
            height_px - steps * HEIGHT_STEP_PX
        } else {
            0
        };
        let [upper, lower] = if self.is_copied {
            [0..0, 0..height_px]
        } else {
            [upper, lower]
        };
        let [sky_width_px, sky_height_px] = self.sky.size_px;
        let fits =
            sky_width_px == width_px && sky_height_px >= wanted_px && sky_height_px / 2 < wanted_px;
        if wanted_px > 0 && !fits {
            let is_outgrown = sky_width_px == width_px && sky_height_px < wanted_px;
            let size_px = [width_px, if is_outgrown { height_px } else { wanted_px }];
            self.sky = sky_texture(device, &self.sky_layout, self.sky_format, size_px);
        }
        self.bands = [
            Band {
                lift_px: if self.sky.size_px[1] == height_px {
                    0
                } else {
                    upper.start
                },
                rows: upper,
            },
            Band {
                lift_px: height_px.saturating_sub(self.sky.size_px[1]),
                rows: lower,
            },
        ];
    }

    pub(crate) fn write(
        &mut self,
        device: &wgpu::Device,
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
        let [width_px, height_px] = self.screen_px;
        let read = |lens: &LensInstance| Reading::new(lens, pixels_per_dp, height_px);
        let is_reader = |lens: &&LensInstance| {
            lens.alpha > 0.0 && (lens.kind == LensKind::Ring || !draw.glass_solid)
        };
        self.blur_level = 0.0;
        let mut rows = [const { 0..0 }; MAX_LENSES];
        let mut readers = 0;
        for reading in draw.lenses.iter().filter(is_reader).map(read) {
            if !reading.rows.is_empty() {
                self.blur_level = self.blur_level.max(reading.level);
                rows[readers] = reading.rows;
                readers += 1;
            }
        }
        if self.encode_srgb || draw.night > 0.0 {
            rows[0] = 0..height_px;
            readers = 1;
        }
        self.keep(device, &mut rows[..readers]);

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
            let reading = read(lens);
            let [upper, lower] = &self.bands;
            let band = if upper.rows.contains(&reading.rows.start) {
                upper
            } else {
                lower
            };
            let values = [
                lens.radius_px,
                lens.edge_dp,
                lens.alpha,
                kind,
                reading.level,
                reading.reach_px,
                band.lift_px as f32,
            ];
            write_f32s(bytes, lens.rect_px.into_iter().chain(values));
        }
        queue.write_buffer(&self.lenses, 0, &lenses);
        self.lens_count = count;

        let [solid, encode_srgb] = [draw.glass_solid, self.encode_srgb].map(f32::from);
        let values = [
            width_px as f32,
            height_px as f32,
            self.sky.size_px[0] as f32,
            self.sky.size_px[1] as f32,
            pixels_per_dp,
            draw.glass_shade,
            solid,
            draw.night,
            encode_srgb,
        ];
        let mut bytes = [0; UNIFORM_BYTES];
        write_f32s(&mut bytes, values);
        queue.write_buffer(&self.uniforms, 0, &bytes);
        Ok(())
    }

    pub(crate) fn soften(&self, encoder: &mut wgpu::CommandEncoder) {
        for (sharper_level, pair) in (0u8..).zip(self.sky.levels.windows(2)) {
            let [sharper, softer] = pair else { continue };
            if f32::from(sharper_level) >= self.blur_level {
                return;
            }
            let mut pass = begin_pass(encoder, &softer.target, wgpu::Color::BLACK);
            pass.set_pipeline(&self.soften);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, &sharper.bind_group, &[]);
            pass.set_vertex_buffer(0, self.lenses.slice(..));
            pass.draw(0..4, 0..self.lens_count);
        }
    }

    pub(crate) fn copy(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.uniform_group, &[]);
        pass.set_bind_group(1, &self.sky.bind_group, &[]);
        pass.set_pipeline(&self.copy);
        pass.draw(0..3, 0..1);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.lens_count > 0 {
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_bind_group(1, &self.sky.bind_group, &[]);
            pass.set_pipeline(&self.lens);
            pass.set_vertex_buffer(0, self.lenses.slice(..));
            pass.draw(0..4, 0..self.lens_count);
        }
    }
}

fn sky_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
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
        format,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bands_hold_every_row_and_drop_the_widest_gap() {
        for (rows, expected) in [
            (&[][..], [0..0, 100..100]),
            (&[(8, 24)][..], [8..24, 100..100]),
            (&[(72, 100)][..], [0..0, 72..100]),
            (&[(0, 100)][..], [0..0, 0..100]),
            (&[(64, 100), (0, 16)][..], [0..16, 64..100]),
            (&[(40, 56), (0, 16), (80, 96)][..], [0..16, 40..100]),
            (&[(0, 16), (24, 40), (80, 100)][..], [0..40, 80..100]),
            (&[(0, 64), (8, 16), (72, 80)][..], [0..80, 100..100]),
            (&[(16, 48), (48, 64)][..], [16..64, 100..100]),
        ] {
            let mut rows: Vec<Range<u32>> = rows.iter().map(|&(start, end)| start..end).collect();
            assert_eq!(split(&mut rows, 100), expected, "{rows:?}");
        }
    }

    fn lens(top_px: f32, height_px: f32, kind: LensKind) -> LensInstance {
        LensInstance {
            rect_px: [40.0, top_px, 1000.0, height_px],
            radius_px: 60.0,
            edge_dp: 16.0,
            alpha: 1.0,
            kind,
        }
    }

    #[test]
    fn a_blurred_lens_reads_beyond_its_edge() {
        let bar = Reading::new(&lens(120.0, 150.0, LensKind::Bar), 2.4, 2400);
        assert_eq!((bar.level, bar.rows), (1.0, 112..280));
        let panel = Reading::new(&lens(1500.0, 700.0, LensKind::Panel), 2.4, 2400);
        assert_eq!((panel.level, panel.rows), (1.9, 1488..2216));
        let below = Reading::new(&lens(2500.0, 90.0, LensKind::Bar), 2.4, 2400);
        assert!(below.rows.is_empty());
        let above = Reading::new(&lens(-300.0, 90.0, LensKind::Bar), 2.4, 2400);
        assert!(above.rows.is_empty());
    }

    #[test]
    fn the_sky_texture_is_only_as_high_as_glass_needs() {
        let (gpu, _) = crate::open_gpu(crate::Backend::Vulkan, &|_| Ok(None)).unwrap();
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let mut glass = GlassPipeline::new(&gpu.device, format, [1080, 2400]);
        let bars = [
            lens(120.0, 126.0, LensKind::Bar),
            lens(2220.0, 147.0, LensKind::Bar),
        ];
        let sheet = [lens(900.0, 1500.0, LensKind::Panel)];
        let tall = [lens(200.0, 2200.0, LensKind::Panel)];
        for (lenses, solid, night, expected_px, is_copied) in [
            (&[][..], false, 0.0, 1, false),
            (&bars[..], true, 0.0, 1, false),
            (&sheet[..], false, 0.0, 1632, false),
            (&[][..], false, 0.0, 1632, false),
            (&sheet[..], false, 0.5, 2400, true),
            (&sheet[..], false, 0.0, 2400, false),
            (&bars[..], false, 0.0, 352, false),
            (&sheet[..], false, 0.0, 2400, false),
            (&bars[..], false, 0.0, 352, false),
            (&tall[..], false, 0.0, 2400, true),
        ] {
            let draw = DrawList {
                lenses: lenses.to_vec(),
                glass_solid: solid,
                night,
                ..crate::tests::empty()
            };
            glass.write(&gpu.device, &gpu.queue, 2.625, &draw).unwrap();
            assert_eq!(glass.is_copied(), is_copied);
            assert_eq!(
                glass.sky.size_px[1], expected_px,
                "{lenses:?} {solid} {night}"
            );
        }
        glass.resize(&gpu.device, [1080, 2340]);
        for (lenses, expected_px) in [(&sheet[..], 2340), (&bars[..], 292)] {
            let draw = DrawList {
                lenses: lenses.to_vec(),
                ..crate::tests::empty()
            };
            glass.write(&gpu.device, &gpu.queue, 2.625, &draw).unwrap();
            assert!(!glass.is_copied());
            assert_eq!(glass.sky.size_px[1], expected_px, "{lenses:?}");
        }
    }
}
