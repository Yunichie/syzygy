use crate::records::PADDING_BYTES;
use crate::{RenderError, arcs, discs, glass, labels, points, write_f32s};

const UNIFORM_SLOTS: usize = 4;
const UNIFORM_SLOT_BYTES: usize = 256;
const HEAD_BYTES: usize = UNIFORM_SLOTS * UNIFORM_SLOT_BYTES + PADDING_BYTES;
const MOST_BYTES: usize = HEAD_BYTES
    + points::MOST_BYTES
    + discs::MOST_BYTES
    + glass::MOST_BYTES
    + arcs::MOST_BYTES
    + labels::MOST_BYTES;

pub(crate) struct FrameInstances {
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
    written: Vec<u8>,
}

impl FrameInstances {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame"),
                size: MOST_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            bytes: Vec::with_capacity(MOST_BYTES),
            written: Vec::with_capacity(MOST_BYTES),
        }
    }

    pub(crate) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
        self.bytes.resize(HEAD_BYTES, 0);
    }

    pub(crate) fn uniforms(
        &self,
        device: &wgpu::Device,
        label: &str,
        slot: usize,
    ) -> (wgpu::BindGroupLayout, wgpu::BindGroup) {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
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
            label: Some(label),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.buffer,
                    offset: (slot * UNIFORM_SLOT_BYTES) as u64,
                    size: wgpu::BufferSize::new(UNIFORM_SLOT_BYTES as u64),
                }),
            }],
        });
        (layout, bind_group)
    }

    pub(crate) fn write_uniforms(&mut self, slot: usize, values: impl IntoIterator<Item = f32>) {
        let slots = self.bytes.as_chunks_mut::<UNIFORM_SLOT_BYTES>().0;
        if let Some(bytes) = slots.get_mut(slot) {
            write_f32s(bytes, values);
        }
    }

    pub(crate) fn push<const N: usize>(&mut self, records: impl Iterator<Item = [u8; N]>) -> u64 {
        let start = self.bytes.len() as u64;
        self.bytes.extend(records.flatten());
        start
    }

    pub(crate) fn write(&mut self, queue: &wgpu::Queue) {
        if self.bytes != self.written {
            queue.write_buffer(&self.buffer, 0, &self.bytes);
            self.written.clone_from(&self.bytes);
        }
    }
}

pub(crate) fn count_up_to(most: usize, name: &str, instances: usize) -> Result<u32, RenderError> {
    u32::try_from(instances)
        .ok()
        .filter(|_| instances <= most)
        .ok_or_else(|| RenderError::InvalidArgument {
            reason: format!("too many {name}: {instances}, at most {most}"),
        })
}
