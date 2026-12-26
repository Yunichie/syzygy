use crate::records::PADDING_BYTES;
use crate::{RenderError, arcs, discs, labels, points};

const MOST_BYTES: usize =
    PADDING_BYTES + points::MOST_BYTES + discs::MOST_BYTES + arcs::MOST_BYTES + labels::MOST_BYTES;

pub(crate) struct FrameInstances {
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
    written: Vec<u8>,
}

impl FrameInstances {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame instances"),
                size: MOST_BYTES as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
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
        self.bytes.resize(PADDING_BYTES, 0);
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
