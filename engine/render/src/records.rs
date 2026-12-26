use std::ops::Range;

use crate::RenderError;

const SLOTS: usize = 5;
const PAIR_BYTES: usize = 8;
const VERTICES: u32 = 3;
const ATTRIBUTES: [wgpu::VertexAttribute; SLOTS] = [pair(0), pair(1), pair(2), pair(3), pair(4)];

pub(crate) const RECORD_BYTES: usize = 24;
pub(crate) const PADDING_BYTES: usize = 2 * PAIR_BYTES;

const fn pair(shader_location: u32) -> wgpu::VertexAttribute {
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32x2,
        offset: 0,
        shader_location,
    }
}

pub(crate) fn from_words(words: [u32; RECORD_BYTES / 4]) -> [u8; RECORD_BYTES] {
    let mut bytes = [0; RECORD_BYTES];
    for (chunk, word) in bytes.as_chunks_mut().0.iter_mut().zip(words) {
        *chunk = word.to_ne_bytes();
    }
    bytes
}

pub(crate) fn slots() -> [Option<wgpu::VertexBufferLayout<'static>>; SLOTS] {
    ATTRIBUTES.each_ref().map(|attribute| {
        Some(wgpu::VertexBufferLayout {
            array_stride: PAIR_BYTES as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: std::slice::from_ref(attribute),
        })
    })
}

pub(crate) fn buffer(
    device: &wgpu::Device,
    label: &str,
    records: &[[u8; RECORD_BYTES]],
) -> Result<wgpu::Buffer, RenderError> {
    let bytes = records.as_flattened();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (bytes.len() + 2 * PADDING_BYTES) as u64,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: true,
    });
    buffer
        .get_mapped_range_mut(..)
        .map_err(|error| RenderError::Setup {
            reason: error.to_string(),
        })?
        .slice(PADDING_BYTES..PADDING_BYTES + bytes.len())
        .copy_from_slice(bytes);
    buffer.unmap();
    Ok(buffer)
}

pub(crate) fn draw(
    pass: &mut wgpu::RenderPass<'_>,
    pipeline: &wgpu::RenderPipeline,
    view: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    first_byte: u64,
    ranges: impl IntoIterator<Item = Range<u32>>,
) {
    let mut ranges = ranges
        .into_iter()
        .filter(|range| !range.is_empty())
        .peekable();
    if ranges.peek().is_none() {
        return;
    }
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, view, &[]);
    let first_pair = first_byte - PADDING_BYTES as u64;
    for (slot, start) in (0..).zip((first_pair..).step_by(PAIR_BYTES)).take(SLOTS) {
        pass.set_vertex_buffer(slot, buffer.slice(start..));
    }
    for range in ranges {
        pass.draw(VERTICES * range.start..VERTICES * range.end, 0..1);
    }
}
