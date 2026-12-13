//! Immutable mesh buffers and packed geometry uploads.
use metal::{Buffer, DeviceRef, MTLResourceOptions};
use zipzi_render::gpu::Vertex;

/// Immutable buffers can be retained by several submitted command buffers.
/// An edit replaces only changed buffers; it never overwrites in-flight data.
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
