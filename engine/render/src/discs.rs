use crate::{
    DiscInstance, MAX_DISCS, MAX_MAPS, RenderError, Shading, create_pipeline, texture_group,
    texture_layout, write_f32s,
};

const INSTANCE_BYTES: usize = 136;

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

fn half_size(rgba: &[u8], [width_px, height_px]: [usize; 2]) -> Vec<u8> {
    let texels = rgba.as_chunks::<4>().0;
    (0..(height_px / 2).max(1))
        .flat_map(|y| (0..(width_px / 2).max(1)).map(move |x| (2 * x, 2 * y)))
        .flat_map(|(x, y)| {
            let (right, below) = ((x + 1).min(width_px - 1), (y + 1).min(height_px - 1));
            let corners = [(x, y), (right, y), (x, below), (right, below)]
                .map(|(x, y)| texels[y * width_px + x]);
            [0, 1, 2, 3].map(|channel| {
                let sum: u16 = corners.iter().map(|texel| u16::from(texel[channel])).sum();
                u8::try_from(sum / 4).unwrap_or(u8::MAX)
            })
        })
        .collect()
}

pub(crate) struct DiscsPipeline {
    pipeline: wgpu::RenderPipeline,
    discs: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    blank: wgpu::BindGroup,
    maps: [Option<wgpu::BindGroup>; MAX_MAPS],
    drawn: [[Option<usize>; 2]; MAX_DISCS],
    count: usize,
}

impl DiscsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let discs = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("discs"),
            size: (MAX_DISCS * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = texture_layout(device, "map");
        let blank = map_group(device, queue, &layout, [1, 1], &[255; 4]);
        let pipeline = create_pipeline(
            device,
            "discs",
            &[Some(view_layout), Some(&layout), Some(&layout)],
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
                    13 => Float32x2,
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
            layout,
            blank,
            maps: [const { None }; MAX_MAPS],
            drawn: [[None; 2]; MAX_DISCS],
            count: 0,
        }
    }

    pub(crate) fn write(
        &mut self,
        queue: &wgpu::Queue,
        discs: &[DiscInstance],
        sky_linear: [f32; 3],
    ) -> Result<(), RenderError> {
        if discs.len() > MAX_DISCS {
            return Err(RenderError::InvalidArgument {
                reason: format!("too many discs: {}, at most {MAX_DISCS}", discs.len()),
            });
        }
        let loaded = |slot: &usize| self.maps.get(*slot).is_some_and(Option::is_some);
        let mut bytes = [0; MAX_DISCS * INSTANCE_BYTES];
        for ((chunk, drawn), disc) in bytes
            .as_chunks_mut()
            .0
            .iter_mut()
            .zip(&mut self.drawn)
            .zip(discs)
        {
            let ring = disc.ring.filter(|ring| loaded(&ring.map));
            *chunk = instance_bytes(&DiscInstance { ring, ..*disc }, sky_linear);
            *drawn = [disc.map.filter(loaded), ring.map(|ring| ring.map)];
        }
        queue.write_buffer(&self.discs, 0, &bytes);
        self.count = discs.len();
        Ok(())
    }

    pub(crate) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: usize,
        size_px: [u32; 2],
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        check_map(
            device.limits().max_texture_dimension_2d,
            slot,
            size_px,
            rgba.len(),
        )?;
        if let Some(map) = self.maps.get_mut(slot) {
            *map = Some(map_group(device, queue, &self.layout, size_px, rgba));
        }
        Ok(())
    }

    pub(crate) fn map_layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub(crate) fn map(&self, slot: usize) -> Option<&wgpu::BindGroup> {
        self.maps.get(slot)?.as_ref()
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        for (index, slots) in self.drawn.iter().take(self.count).enumerate() {
            for (group, slot) in (1..).zip(slots) {
                let map = slot.and_then(|slot| self.map(slot));
                pass.set_bind_group(group, map.unwrap_or(&self.blank), &[]);
            }
            pass.set_vertex_buffer(0, self.discs.slice((index * INSTANCE_BYTES) as u64..));
            pass.draw(0..4, 0..1);
        }
    }
}

fn map_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    size_px: [u32; 2],
    rgba: &[u8],
) -> wgpu::BindGroup {
    let [width, height] = size_px;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("map"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: width.max(height).ilog2() + 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let mut level = std::borrow::Cow::Borrowed(rgba);
    for mip_level in 0..texture.mip_level_count() {
        let [width, height] = size_px.map(|side| (side >> mip_level).max(1));
        if mip_level > 0 {
            let larger = size_px.map(|side| (side >> (mip_level - 1)).max(1) as usize);
            level = half_size(&level, larger).into();
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                mip_level,
                ..texture.as_image_copy()
            },
            &level,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    texture_group(
        device,
        "map",
        layout,
        &texture.create_view(&wgpu::TextureViewDescriptor::default()),
        wgpu::AddressMode::Repeat,
    )
}
