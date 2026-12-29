use crate::frame::{FrameInstances, count_up_to};
use crate::{
    DiscInstance, MAX_DISCS, MAX_MAPS, Pipeline, RenderError, Shading, create_pipeline,
    texture_group, texture_layout, write_f32s,
};

const INSTANCE_BYTES: usize = 124;

const BAND_BYTES: u32 = 1 << 19;
const BANDS_AT_ONCE: u32 = 2;
const EDGE_PX: f32 = 4.0;
pub(crate) const MOST_BYTES: usize = MAX_DISCS * INSTANCE_BYTES;

fn instance_bytes(disc: &DiscInstance) -> [u8; INSTANCE_BYTES] {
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
            .chain([disc.alpha, shading])
            .chain(disc.ring.map_or([0.0; 2], |ring| [ring.inner, ring.outer])),
    );
    bytes
}

pub(crate) fn check_map(
    max_side_px: u32,
    slot: usize,
    size_px: [u32; 2],
    length: usize,
) -> Result<(), RenderError> {
    let sides_fit = size_px.iter().all(|side| (1..=max_side_px).contains(side));
    let expected = u64::from(size_px[0]) * u64::from(size_px[1]);
    if slot < MAX_MAPS && sides_fit && Some(expected * 4) == u64::try_from(length).ok() {
        return Ok(());
    }
    Err(RenderError::InvalidArgument {
        reason: format!(
            "{length} bytes for map {slot} of {size_px:?} px, side up to {max_side_px}"
        ),
    })
}

fn halve(band: &[u8], row_bytes: usize, half: &mut [u8]) {
    let is_strip = row_bytes == 4 || band.len() == row_bytes;
    let [rows_bytes, half_row_bytes, below_at] = if is_strip {
        [band.len(), half.len(), 0]
    } else {
        [2 * row_bytes, row_bytes / 8 * 4, row_bytes]
    };
    let half_rows = half.chunks_exact_mut(half_row_bytes);
    for (half_row, above) in half_rows.zip(band.chunks(rows_bytes)) {
        let below = &above[below_at..];
        let wide_at = half_row.len() / 16 * 16;
        let (wide, narrow) = half_row.split_at_mut(wide_at);
        average::<32, 16>(above, below, wide);
        average::<8, 4>(&above[2 * wide_at..], &below[2 * wide_at..], narrow);
    }
}

fn average<const FROM: usize, const TO: usize>(above: &[u8], below: &[u8], half: &mut [u8]) {
    let pairs = above.as_chunks::<FROM>().0.iter().zip(below.as_chunks().0);
    for (texels, (above, below)) in half.as_chunks_mut::<TO>().0.iter_mut().zip(pairs) {
        let below: &[u8; FROM] = below;
        let sums: [u16; FROM] =
            std::array::from_fn(|at| u16::from(above[at]) + u16::from(below[at]));
        *texels = std::array::from_fn(|at| {
            let left = at / 4 * 8 + at % 4;
            let [mean, _] = ((sums[left] + sums[left + 4]) / 4).to_le_bytes();
            mean
        });
    }
}

fn is_unseen(disc: &DiscInstance, shown_px: [f32; 2]) -> bool {
    let widest = disc.ring.map_or(1.0, |ring| ring.outer.max(1.0));
    let [right_px, up_px] = [disc.right_px, disc.up_px].map(|[x, y]| x.hypot(y));
    let reach_px = widest * (right_px + up_px) + EDGE_PX;
    let mut sides = disc.centre_px.iter().zip(shown_px);
    disc.alpha <= 0.0
        || sides.any(|(at_px, side_px)| at_px + reach_px < 0.0 || at_px - reach_px > side_px)
}

pub(crate) struct DiscsPipeline {
    pipeline: Pipeline,
    frame: wgpu::Buffer,
    first_byte: u64,
    layout: wgpu::BindGroupLayout,
    blank: wgpu::BindGroup,
    maps: [Option<wgpu::BindGroup>; MAX_MAPS],
    drawn: [Option<[Option<usize>; 2]>; MAX_DISCS],
    count: usize,
}

impl DiscsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
    ) -> Self {
        let layout = texture_layout(device, "map");
        let nothing_smaller = SmallerMaps {
            size_px: [1, 1],
            levels: Vec::new(),
        };
        let blank = map_group(device, queue, &layout, &[255; 4], &nothing_smaller);
        let pipeline = create_pipeline(
            device,
            "discs",
            &[Some(view_layout), Some(&layout), Some(&layout)],
            shader!("view"; "discs"),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &const {
                    wgpu::vertex_attr_array![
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
                        10 => Float32,
                        11 => Float32,
                        12 => Float32x2,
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
            layout,
            blank,
            maps: [const { None }; MAX_MAPS],
            drawn: [None; MAX_DISCS],
            count: 0,
        }
    }

    pub(crate) fn write(
        &mut self,
        frame: &mut FrameInstances,
        discs: &[DiscInstance],
        sky_px: [f32; 2],
    ) -> Result<(), RenderError> {
        self.count = count_up_to(MAX_DISCS, "discs", discs.len())? as usize;
        let maps = &self.maps;
        let loaded = |slot: &usize| maps.get(*slot).is_some_and(Option::is_some);
        let shown = discs.iter().zip(&mut self.drawn).map(|(disc, drawn)| {
            let ring = disc.ring.filter(|ring| loaded(&ring.map));
            *drawn = (!is_unseen(disc, sky_px))
                .then_some([disc.map.filter(loaded), ring.map(|ring| ring.map)]);
            instance_bytes(&DiscInstance { ring, ..*disc })
        });
        self.first_byte = frame.push(shown);
        Ok(())
    }

    pub(crate) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: usize,
        rgba: &[u8],
        smaller: &SmallerMaps,
    ) -> Result<(), RenderError> {
        check_map(
            device.limits().max_texture_dimension_2d,
            slot,
            smaller.size_px,
            rgba.len(),
        )?;
        if let Some(map) = self.maps.get_mut(slot) {
            *map = Some(map_group(device, queue, &self.layout, rgba, smaller));
        }
        Ok(())
    }

    pub(crate) fn map_layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub(crate) fn map(&self, slot: usize) -> Option<&wgpu::BindGroup> {
        self.maps.get(slot)?.as_ref()
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (index, slots) in self.drawn.iter().take(self.count).enumerate() {
            let Some(slots) = slots else {
                continue;
            };
            pass.set_pipeline(&self.pipeline);
            for (group, slot) in (1..).zip(slots) {
                let map = slot.and_then(|slot| self.map(slot));
                pass.set_bind_group(group, map.unwrap_or(&self.blank), &[]);
            }
            pass.set_vertex_buffer(
                0,
                self.frame
                    .slice(self.first_byte + (index * INSTANCE_BYTES) as u64..),
            );
            pass.draw(0..4, 0..1);
        }
    }
}

fn side_px(size_px: [u32; 2], mip_level: u32) -> [u32; 2] {
    size_px.map(|side| (side >> mip_level).max(1))
}

fn level_count([width, height]: [u32; 2]) -> u32 {
    width.max(height).ilog2() + 1
}

pub struct SmallerMaps {
    size_px: [u32; 2],
    levels: Vec<Vec<u8>>,
}

impl SmallerMaps {
    pub fn new(size_px: [u32; 2], rgba: &[u8]) -> Result<Self, RenderError> {
        check_map(u32::MAX, 0, size_px, rgba.len())?;
        let mut levels: Vec<Vec<u8>> = Vec::new();
        for mip_level in 1..level_count(size_px) {
            let [above_width, _] = side_px(size_px, mip_level - 1);
            let [width, height] = side_px(size_px, mip_level);
            let mut level = vec![0; (width * height * 4) as usize];
            let above = levels.last().map_or(rgba, Vec::as_slice);
            halve(above, (above_width * 4) as usize, &mut level);
            levels.push(level);
        }
        Ok(Self { size_px, levels })
    }

    pub fn size_px(&self) -> [u32; 2] {
        self.size_px
    }
}

fn map_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    rgba: &[u8],
    smaller: &SmallerMaps,
) -> wgpu::BindGroup {
    let size_px = smaller.size_px;
    let [width, height] = size_px;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("map"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: level_count(size_px),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let levels = std::iter::once(rgba).chain(smaller.levels.iter().map(Vec::as_slice));
    for (mip_level, level) in (0..).zip(levels) {
        let [width, height] = side_px(size_px, mip_level);
        let row_bytes = width * 4;
        let band_height = (BAND_BYTES / row_bytes).max(1);
        let bands = level.chunks((band_height * row_bytes) as usize);
        for (y, band) in (0..height).step_by(band_height as usize).zip(bands) {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level,
                    origin: wgpu::Origin3d { x: 0, y, z: 0 },
                    ..texture.as_image_copy()
                },
                band,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width,
                    height: band_height.min(height - y),
                    depth_or_array_layers: 1,
                },
            );
            if (y / band_height + 1).is_multiple_of(BANDS_AT_ONCE) {
                queue.submit([]);
            }
        }
    }
    texture_group(
        device,
        "map",
        layout,
        &texture.create_view(&wgpu::TextureViewDescriptor::default()),
        wgpu::AddressMode::Repeat,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RingInstance;

    #[test]
    fn halving_averages_neighbours_of_any_size() {
        for [width, height] in [
            [2, 2],
            [8, 6],
            [7, 5],
            [2, 9],
            [1, 2],
            [1, 7],
            [5, 1],
            [11, 4],
            [11, 1],
        ] {
            let rgba: Vec<u8> = (0..=u8::MAX)
                .rev()
                .step_by(7)
                .cycle()
                .take(width * height * 4)
                .collect();
            let [half_width, half_height] = [width, height].map(|side| (side / 2).max(1));
            let mut half = vec![0; half_width * half_height * 4];
            halve(&rgba, width * 4, &mut half);
            for (index, found) in half.into_iter().enumerate() {
                let (texel, channel) = (index / 4, index % 4);
                let [x, y] = [texel % half_width, texel / half_width].map(|at| 2 * at);
                let corners = [[x, y], [x + 1, y], [x, y + 1], [x + 1, y + 1]].map(|[x, y]| {
                    let texel = y.min(height - 1) * width + x.min(width - 1);
                    u16::from(rgba[texel * 4 + channel])
                });
                let expected = corners.iter().sum::<u16>() / 4;
                assert_eq!(u16::from(found), expected, "{width}×{height} {index}");
            }
        }
    }

    #[test]
    fn discs_beside_the_screen_or_faded_out_are_unseen() {
        let ring = RingInstance {
            map: 0,
            inner: 1.2,
            outer: 2.0,
        };
        for (centre_px, ring, expected) in [
            ([50.0, 50.0], None, false),
            ([-13.0, 50.0], None, false),
            ([-15.0, 50.0], None, true),
            ([-15.0, 50.0], Some(ring), false),
            ([-25.0, 50.0], Some(ring), true),
            ([50.0, 213.0], None, false),
            ([50.0, 215.0], None, true),
            ([f32::NAN, 50.0], None, false),
        ] {
            let disc = DiscInstance {
                centre_px,
                right_px: [3.0, 4.0],
                up_px: [4.0, -3.0],
                ring,
                ..crate::tests::full_disc()
            };
            let found = is_unseen(&disc, [100.0, 200.0]);
            assert_eq!(found, expected, "{centre_px:?} {ring:?}");
            let faded = DiscInstance { alpha: 0.0, ..disc };
            assert!(is_unseen(&faded, [100.0, 200.0]));
        }
    }
}
