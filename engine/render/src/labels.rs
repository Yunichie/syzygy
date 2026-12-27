use crate::frame::{FrameInstances, count_up_to};
use crate::{
    ATLAS_SIZE_PX, AtlasRect, LabelInstance, MAX_LABELS, Pipeline, RenderError, create_pipeline,
    texture_group, texture_layout, write_f32s,
};

const INSTANCE_BYTES: usize = 52;
const FIRST_ATLAS_HEIGHT_PX: u32 = 256;

pub(crate) const MOST_BYTES: usize = MAX_LABELS * INSTANCE_BYTES;

fn instance_bytes(label: &LabelInstance) -> [u8; INSTANCE_BYTES] {
    let mut bytes = [0; INSTANCE_BYTES];
    write_f32s(
        &mut bytes,
        label
            .direction
            .into_iter()
            .chain(label.offset_px)
            .chain(label.size_px)
            .chain(label.atlas_px)
            .chain(label.ink_linear)
            .chain([label.alpha]),
    );
    bytes
}

pub(crate) fn label_bytes(
    labels: &[LabelInstance],
) -> Result<(u32, impl Iterator<Item = [u8; INSTANCE_BYTES]>), RenderError> {
    let count = count_up_to(MAX_LABELS, "labels", labels.len())?;
    Ok((count, labels.iter().map(instance_bytes)))
}

pub(crate) fn check_upload(rect: AtlasRect, ink_and_halo: &[u8]) -> Result<(), RenderError> {
    let invalid = |reason: String| Err(RenderError::InvalidArgument { reason });
    if rect.width_px == 0 || rect.height_px == 0 {
        return invalid(format!("empty atlas rect {rect:?}"));
    }
    let inside = |start: u32, length: u32| {
        start
            .checked_add(length)
            .is_some_and(|end| end <= ATLAS_SIZE_PX)
    };
    if !inside(rect.x_px, rect.width_px) || !inside(rect.y_px, rect.height_px) {
        return invalid(format!("atlas rect {rect:?} reaches past the atlas"));
    }
    let expected = rect
        .width_px
        .checked_mul(rect.height_px)
        .and_then(|count| usize::try_from(count).ok()?.checked_mul(2));
    if expected != Some(ink_and_halo.len()) {
        return invalid(format!(
            "{} ink and halo bytes for atlas rect {rect:?}",
            ink_and_halo.len()
        ));
    }
    Ok(())
}

fn atlas_height_px(rect: AtlasRect) -> u32 {
    let end_px = rect.y_px.saturating_add(rect.height_px);
    let with_empty_row_px = end_px.saturating_add(1).min(ATLAS_SIZE_PX);
    with_empty_row_px
        .next_power_of_two()
        .max(FIRST_ATLAS_HEIGHT_PX)
}

fn create_atlas(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    height_px: u32,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let atlas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("atlas"),
        size: wgpu::Extent3d {
            width: ATLAS_SIZE_PX,
            height: height_px,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let bind_group = texture_group(
        device,
        "atlas",
        layout,
        &atlas.create_view(&wgpu::TextureViewDescriptor::default()),
        wgpu::AddressMode::ClampToEdge,
    );
    (atlas, bind_group)
}

pub(crate) struct LabelsPipeline {
    pipeline: Pipeline,
    atlas_layout: wgpu::BindGroupLayout,
    atlas: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    frame: wgpu::Buffer,
    first_byte: u64,
    label_count: u32,
}

impl LabelsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
    ) -> Self {
        let atlas_layout = texture_layout(device, "atlas");
        let (atlas, atlas_bind_group) = create_atlas(device, &atlas_layout, FIRST_ATLAS_HEIGHT_PX);
        let pipeline = create_pipeline(
            device,
            "labels",
            &[Some(view_layout), Some(&atlas_layout)],
            shader!("view"; "labels"),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &const {
                    wgpu::vertex_attr_array![
                        0 => Float32x3,
                        1 => Float32x2,
                        2 => Float32x2,
                        3 => Float32x2,
                        4 => Float32x3,
                        5 => Float32,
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
            atlas_layout,
            atlas,
            atlas_bind_group,
            frame: frame.clone(),
            first_byte: 0,
            label_count: 0,
        }
    }

    fn grow_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, height_px: u32) {
        let (atlas, bind_group) = create_atlas(device, &self.atlas_layout, height_px);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_texture(
            self.atlas.as_image_copy(),
            atlas.as_image_copy(),
            self.atlas.size(),
        );
        queue.submit([encoder.finish()]);
        self.atlas = atlas;
        self.atlas_bind_group = bind_group;
    }

    pub(crate) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rect: AtlasRect,
        ink_and_halo: &[u8],
    ) -> Result<(), RenderError> {
        check_upload(rect, ink_and_halo)?;
        let height_px = atlas_height_px(rect);
        if height_px > self.atlas.height() {
            self.grow_atlas(device, queue, height_px);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.atlas,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: rect.x_px,
                    y: rect.y_px,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            ink_and_halo,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(rect.width_px * 2),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: rect.width_px,
                height: rect.height_px,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    pub(crate) fn write_labels(
        &mut self,
        frame: &mut FrameInstances,
        labels: &[LabelInstance],
    ) -> Result<(), RenderError> {
        let (count, bytes) = label_bytes(labels)?;
        self.first_byte = frame.push(bytes);
        self.label_count = count;
        Ok(())
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, view: &wgpu::BindGroup) {
        if self.label_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_bind_group(1, &self.atlas_bind_group, &[]);
        pass.set_vertex_buffer(0, self.frame.slice(self.first_byte..));
        pass.draw(0..4, 0..self.label_count);
    }
}
