//! Incremental geometry for backends retaining immutable mesh buffers.

use std::sync::Arc;
use zipzi_contract::{
    evaluation::{Drawable, DrawableFrame},
    model::Status,
};

pub fn validate_buffer_sizes(
    frame: &DrawableFrame,
    stride: usize,
    limit: u64,
    backend: &str,
) -> Result<(), Status> {
    for mesh in &frame.drawables {
        if (mesh.positions.len() as u64).saturating_mul(stride as u64) > limit
            || std::mem::size_of_val(mesh.indices.as_ref()) as u64 > limit
            || mesh.indices.len() > u32::MAX as usize
        {
            return Err(Status::error(
                "GPU_BUFFER_LIMIT",
                format!("{} exceeds the {backend} mesh buffer limit.", mesh.id),
            ));
        }
    }
    Ok(())
}

/// Metal packs positions and UVs together. wgpu uploads those streams independently.
pub struct Changes {
    pub positions: bool,
    pub uvs: bool,
    pub indices: bool,
}

impl Changes {
    #[inline]
    pub fn between(previous: Option<&Drawable>, mesh: &Drawable) -> Self {
        let Some(old) = previous else {
            return Self {
                positions: true,
                uvs: true,
                indices: true,
            };
        };
        Self {
            positions: old.positions != mesh.positions,
            uvs: !Arc::ptr_eq(&old.uvs, &mesh.uvs) && old.uvs != mesh.uvs,
            indices: !Arc::ptr_eq(&old.indices, &mesh.indices) && old.indices != mesh.indices,
        }
    }

    pub fn any(&self) -> bool {
        self.positions || self.uvs || self.indices
    }
}

/// Pack only changed slots, keeping whole meshes together. Cap each shared
/// allocation so a small unchanged mesh cannot pin an arbitrarily large buffer.
/// A single mesh larger than the cap has already passed the device limit check.
pub fn upload_slabs<T, B>(
    slots: &[usize],
    device_limit: u64,
    mut append: impl FnMut(usize, &mut Vec<T>),
    mut upload: impl FnMut(&[T]) -> B,
    mut bind: impl FnMut(usize, &B, u64, u64),
    length: impl Fn(usize) -> usize,
) -> usize {
    let limit = device_limit.min(4 * 1024 * 1024) as usize / size_of::<T>();
    let mut data = Vec::new();
    let mut uploads = 0;
    let mut remaining = slots;
    while let Some((&first, rest)) = remaining.split_first() {
        let mut count = length(first);
        let mut end = 1;
        for &slot in rest {
            let next = count + length(slot);
            if next > limit {
                break;
            }
            count = next;
            end += 1;
        }
        let (batch, tail) = remaining.split_at(end);
        data.clear();
        data.reserve(count);
        for &slot in batch {
            append(slot, &mut data);
        }
        debug_assert_eq!(data.len(), count);
        let buffer = upload(&data);
        let mut offset = 0;
        for &slot in batch {
            let bytes = (length(slot) * size_of::<T>()) as u64;
            bind(slot, &buffer, offset, bytes);
            offset += bytes;
        }
        remaining = tail;
        uploads += 1;
    }
    uploads
}

#[test]
fn slabs_respect_boundaries_and_report_byte_ranges() {
    let sizes = [1, 4, 2, 0, 2];
    let mut ranges = Vec::new();
    let n = upload_slabs(
        &[0, 2, 1, 3, 4],
        12,
        |i, dst| dst.extend(std::iter::repeat_n(i as u32, sizes[i])),
        |data| data.to_vec(),
        |i, data, start, len| {
            ranges.push((i, start, len));
            assert_eq!(
                &data[start as usize / 4..(start + len) as usize / 4],
                vec![i as u32; sizes[i]]
            );
        },
        |i| sizes[i],
    );
    assert_eq!(n, 3);
    assert_eq!(
        ranges,
        [(0, 0, 4), (2, 4, 8), (1, 0, 16), (3, 0, 0), (4, 0, 8)]
    );
}
