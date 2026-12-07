use super::{DocumentState, Mesh, Offscreen};
use crate::model_validation::Model;
use std::collections::BTreeMap;
use zipzi_contract::authoring::ObjectKind;

/// An ordered reference from a mask owner to a mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaskReference<'a> {
    pub owner_kind: ObjectKind,
    pub owner_id: &'a str,
    /// Zero-based position in the owner's mask list in this snapshot.
    pub position: usize,
    pub mask_id: &'a str,
}

pub(crate) trait MaskRecord {
    const OWNER_KIND: ObjectKind;

    fn mask_targets(&self) -> &[String];
    fn mask_targets_mut(&mut self) -> &mut Vec<String>;

    fn remap_mask_targets(&mut self, ids: &BTreeMap<String, String>) {
        for mask in self.mask_targets_mut() {
            if let Some(copy) = ids.get(mask) {
                mask.clone_from(copy);
            }
        }
    }
}

impl MaskRecord for Mesh {
    const OWNER_KIND: ObjectKind = ObjectKind::Mesh;

    fn mask_targets(&self) -> &[String] {
        &self.masks
    }

    fn mask_targets_mut(&mut self) -> &mut Vec<String> {
        &mut self.masks
    }
}

impl MaskRecord for Offscreen {
    const OWNER_KIND: ObjectKind = ObjectKind::Offscreen;

    fn mask_targets(&self) -> &[String] {
        &self.masks
    }

    fn mask_targets_mut(&mut self) -> &mut Vec<String> {
        &mut self.masks
    }
}

pub(crate) struct MaskOwner<'a> {
    kind: ObjectKind,
    id: &'a str,
    masks: &'a [String],
}

impl<'a> MaskOwner<'a> {
    fn new<R: MaskRecord>(id: &'a str, record: &'a R) -> Self {
        Self {
            kind: R::OWNER_KIND,
            id,
            masks: record.mask_targets(),
        }
    }

    pub(crate) fn references(self) -> impl Iterator<Item = MaskReference<'a>> {
        self.masks
            .iter()
            .enumerate()
            .map(move |(position, mask)| MaskReference {
                owner_kind: self.kind,
                owner_id: self.id,
                position,
                mask_id: mask,
            })
    }
}

fn mask_owners<'a>(
    mesh_order: &'a [String],
    offscreen_order: &'a [String],
    mesh: impl Fn(&str) -> Option<&'a Mesh> + 'a,
    offscreen: impl Fn(&str) -> Option<&'a Offscreen> + 'a,
) -> impl Iterator<Item = MaskOwner<'a>> {
    mesh_order
        .iter()
        .map(move |id| MaskOwner::new(id, mesh(id).unwrap()))
        .chain(
            offscreen_order
                .iter()
                .map(move |id| MaskOwner::new(id, offscreen(id).unwrap())),
        )
}

impl DocumentState {
    /// Enumerate mask references in mesh order, then offscreen order, preserving each mask list.
    pub fn mask_references(&self) -> impl Iterator<Item = MaskReference<'_>> {
        mask_owners(
            self.mesh_order(),
            self.offscreen_order(),
            |id| self.mesh(id),
            |id| self.offscreen(id),
        )
        .flat_map(MaskOwner::references)
    }
}

impl Model<'_> {
    pub(crate) fn mask_owners(&self) -> impl Iterator<Item = MaskOwner<'_>> {
        mask_owners(
            self.mesh_order(),
            self.offscreen_order(),
            |id| self.get_mesh(id),
            |id| self.get_offscreen(id),
        )
    }
}
