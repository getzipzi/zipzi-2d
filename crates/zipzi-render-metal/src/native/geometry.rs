//! Packed geometry uploads and playback vertex storage.
use metal::{
    Buffer, CommandBuffer, CommandBufferRef, DeviceRef, MTLCommandBufferStatus, MTLResourceOptions,
};
use zipzi_render::gpu::Vertex;

/// Buffers stay immutable for the lifetime of every GPU read.
#[derive(Clone)]
pub(super) struct MeshBuffers {
    pub(super) vertex: Buffer,
    pub(super) index: Buffer,
    pub(super) vertex_offset: u64,
    pub(super) index_offset: u64,
    pub(super) index_count: u64,
    pub(super) revision: u64,
}

pub(super) fn upload_buffer<T>(device: &DeviceRef, data: &[T]) -> Buffer {
    if data.is_empty() {
        device.new_buffer(4, MTLResourceOptions::StorageModeShared)
    } else {
        device.new_buffer_with_data(
            data.as_ptr().cast(),
            std::mem::size_of_val(data) as u64,
            MTLResourceOptions::StorageModeShared,
        )
    }
}

// Bound retained storage even if the host queues many frames or a model
// contains a single oversized mesh. Extra slabs use one-shot uploads.
const MAX_SLABS: usize = 4;
const MAX_SLAB_BYTES: u64 = 4 * 1024 * 1024;

struct VertexSlab {
    buffer: Buffer,
    readers: Vec<CommandBuffer>,
}

impl VertexSlab {
    fn retire_completed(&mut self) {
        self.readers.retain(|command| {
            !matches!(
                command.status(),
                MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
            )
        });
    }
}

/// Playback replaces every vertex binding on sync. The active prefix holds
/// this sample's slabs, which may be drawn more than once before the next sync.
#[derive(Default)]
pub(super) struct PlaybackVertices {
    slabs: Vec<VertexSlab>,
    active: usize,
}

impl PlaybackVertices {
    pub(super) fn begin_sample(&mut self) {
        self.active = 0;
        for slab in &mut self.slabs {
            slab.retire_completed();
        }
    }

    pub(super) fn upload(&mut self, device: &DeviceRef, vertices: &[Vertex]) -> Buffer {
        let bytes = bytemuck::cast_slice::<_, u8>(vertices);
        let size = bytes.len() as u64;
        if size == 0 || size > MAX_SLAB_BYTES {
            return upload_buffer(device, vertices);
        }
        let allocate = || {
            device.new_buffer(
                size.next_power_of_two(),
                MTLResourceOptions::StorageModeShared,
            )
        };
        if let Some(i) = (self.active..self.slabs.len()).find(|&i| self.slabs[i].readers.is_empty())
        {
            if self.slabs[i].buffer.length() < size {
                self.slabs[i].buffer = allocate();
            }
            self.slabs.swap(self.active, i);
        } else if self.slabs.len() < MAX_SLABS {
            self.slabs.insert(
                self.active,
                VertexSlab {
                    buffer: allocate(),
                    readers: Vec::new(),
                },
            );
        } else {
            return upload_buffer(device, vertices);
        }
        let buffer = &self.slabs[self.active].buffer;
        self.active += 1;
        // SAFETY: This shared buffer has room for the CPU staging slice,
        // is separate from it, and has no pending GPU readers.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.contents().cast(), bytes.len());
        }
        buffer.clone()
    }

    pub(super) fn record_reads(&mut self, command: &CommandBufferRef) {
        for slab in &mut self.slabs[..self.active] {
            slab.retire_completed();
            slab.readers.push(command.to_owned());
        }
    }
}

impl MeshBuffers {
    pub(super) fn new(
        device: &DeviceRef,
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
        revision: u64,
    ) -> Self {
        Self {
            vertex: upload_buffer(device, &vertices),
            index: upload_buffer(device, &indices),
            vertex_offset: 0,
            index_offset: 0,
            index_count: indices.len() as u64,
            revision,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MetalContext;

    const VERTEX: Vertex = Vertex {
        position: [1., 2.],
        uv: [0., 0.],
        mask_point: [1., 2.],
    };

    #[test]
    fn playback_reuses_storage_only_after_all_reads_finish() {
        metal::objc::rc::autoreleasepool(|| {
            let context = MetalContext::new().unwrap();
            let device = context.device();
            let mut pool = PlaybackVertices::default();
            let first = pool.upload(device, &[VERTEX]);
            let a = context.queue().new_command_buffer();
            let b = context.queue().new_command_buffer();
            pool.record_reads(a);
            a.commit();
            pool.record_reads(b);
            a.wait_until_completed();

            // A redraw of the same sample is encoded but not yet committed.
            pool.begin_sample();
            let next = pool.upload(device, &[VERTEX]);
            assert!(!std::ptr::eq(next.as_ref(), first.as_ref()));
            b.commit();
            b.wait_until_completed();

            pool.begin_sample();
            let other = pool.upload(device, &[VERTEX]);
            let recycled = pool.upload(device, &[VERTEX]);
            assert!(std::ptr::eq(next.as_ref(), other.as_ref()));
            assert!(std::ptr::eq(first.as_ref(), recycled.as_ref()));
        });
    }

    #[test]
    fn playback_keeps_slabs_distinct_and_bounds_retained_storage() {
        metal::objc::rc::autoreleasepool(|| {
            let context = MetalContext::new().unwrap();
            let device = context.device();
            let mut pool = PlaybackVertices::default();
            let buffers: Vec<_> = (0..=MAX_SLABS)
                .map(|_| pool.upload(device, &[VERTEX]))
                .collect();
            assert_eq!(pool.slabs.len(), MAX_SLABS);
            for (i, buffer) in buffers.iter().enumerate() {
                for previous in &buffers[..i] {
                    assert!(!std::ptr::eq(previous.as_ref(), buffer.as_ref()));
                }
            }
            pool.begin_sample();
            let larger = pool.upload(device, &[VERTEX; 8]);
            assert!(larger.length() >= 8 * size_of::<Vertex>() as u64);
            assert_eq!(pool.slabs.len(), MAX_SLABS);
        });
    }
}
