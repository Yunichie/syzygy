use crate::{
    ATLAS_SIZE_PX, AtlasRect, LabelInstance, MAX_LABELS, RenderError, create_pipeline,
    texture_group, texture_layout, write_f32s,
};

const INSTANCE_BYTES: usize = 52;

fn instance_values(label: &LabelInstance) -> [f32; 13] {
    [
        label.direction[0],
        label.direction[1],
        label.direction[2],
        label.offset_px[0],
        label.offset_px[1],
        label.size_px[0],
        label.size_px[1],
        label.atlas_px[0],
        label.atlas_px[1],
        label.ink_linear[0],
        label.ink_linear[1],
        label.ink_linear[2],
        label.alpha,
    ]
}

pub(crate) fn label_bytes(
    labels: &[LabelInstance],
) -> Result<([u8; MAX_LABELS * INSTANCE_BYTES], u32), RenderError> {
    let count = u32::try_from(labels.len())
        .ok()
        .filter(|_| labels.len() <= MAX_LABELS)
        .ok_or_else(|| RenderError::InvalidArgument {
            reason: format!("too many labels: {}, at most {MAX_LABELS}", labels.len()),
        })?;
    let mut bytes = [0; MAX_LABELS * INSTANCE_BYTES];
    write_f32s(&mut bytes, labels.iter().flat_map(instance_values));
    Ok((bytes, count))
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

pub(crate) struct LabelsPipeline {
    pipeline: wgpu::RenderPipeline,
    atlas: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    labels: wgpu::Buffer,
    label_count: u32,
}

impl LabelsPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        view_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE_PX,
                height: ATLAS_SIZE_PX,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let atlas_layout = texture_layout(device, "atlas");
        let atlas_bind_group = texture_group(
            device,
            "atlas",
            &atlas_layout,
            &atlas.create_view(&wgpu::TextureViewDescriptor::default()),
            wgpu::AddressMode::ClampToEdge,
        );
        let labels = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("labels"),
            size: (MAX_LABELS * INSTANCE_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(
            device,
            "labels",
            &[Some(view_layout), Some(&atlas_layout)],
            concat!(include_str!("view.wgsl"), include_str!("labels.wgsl")),
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x2,
                    2 => Float32x2,
                    3 => Float32x2,
                    4 => Float32x3,
                    5 => Float32,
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
            atlas,
            atlas_bind_group,
            labels,
            label_count: 0,
        }
    }

    pub(crate) fn upload(
        &self,
        queue: &wgpu::Queue,
        rect: AtlasRect,
        ink_and_halo: &[u8],
    ) -> Result<(), RenderError> {
        check_upload(rect, ink_and_halo)?;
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
        queue: &wgpu::Queue,
        labels: &[LabelInstance],
    ) -> Result<(), RenderError> {
        let (bytes, count) = label_bytes(labels)?;
        queue.write_buffer(&self.labels, 0, &bytes);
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
        pass.set_vertex_buffer(0, self.labels.slice(..));
        pass.draw(0..4, 0..self.label_count);
    }
}
