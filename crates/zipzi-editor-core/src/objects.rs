//! One immutable, typed projection shared by document panels. Preview changes do not rebuild it.
mod bindings;
mod build;
mod context;
mod details;
mod expressions;
mod influences;
mod masks;
mod motions;
mod physics;
mod properties;
mod scene;
mod skeleton;
mod table;
mod types;

use std::{collections::HashMap, sync::Arc};
use zipzi_core::SharedVec;
use zipzi_core::state::DocumentState as Model;

pub use bindings::BindingInfo;
pub use context::{NavigationContext, PanelContext};
pub use influences::{InfluencePath, ParameterBindings};
pub use properties::editable_property;
pub use table::{SnapshotIter, SnapshotTable};
pub use types::{ObjectInfo, ObjectKind, ObjectRef, Relation, RelationKind};

#[derive(Clone, Debug, Default)]
pub struct ObjectIndex {
    pub objects: SnapshotTable<ObjectInfo>,
    relations: SnapshotTable<Relation>,
    pub bindings: SharedVec<BindingInfo>,
    pub draw_groups: SharedVec<zipzi_core::draw_order::DrawOrderGroup>,
    structure: Arc<ObjectStructure>,
    masks: Arc<masks::MaskRelations>,
    combined_parameters: Option<CombinedParameterRows>,
    // Library names/registrations stay in the main index. Each clip owns
    // its local track, key and event slots and both directions of its edges.
    motions: Arc<Vec<(String, Arc<ObjectIndex>)>>,
}

/// The combined-parameter objects and edges occupy the tail of the tables.
/// Their lookups can be replaced independently of the scene and motion graph.
#[derive(Clone, Debug)]
struct CombinedParameterRows {
    object_start: usize,
    relation_start: usize,
    structure: Arc<ObjectStructure>,
}

/// Slot maps and dependency paths for the main model projection.
#[derive(Clone, Debug, Default)]
struct ObjectStructure {
    slots: HashMap<ObjectRef, usize>,
    motion_tracks: HashMap<usize, motions::TrackLocation>,
    bone_slots: std::ops::Range<usize>,
    tree_slots: Vec<usize>,
    outgoing: HashMap<ObjectRef, Vec<usize>>,
    incoming: HashMap<ObjectRef, Vec<usize>>,
    binding_slots: HashMap<ObjectRef, usize>,
    parameters: HashMap<String, ParameterBindings>,
    influences: zipzi_sdk::dependencies::ParameterInfluenceIndex,
}
impl ObjectIndex {
    /// Keep the same index handle when a new snapshot changes no indexed data.
    pub(crate) fn update_shared(
        index: &mut Arc<Self>,
        update: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        if let Some(unique) = Arc::get_mut(index) {
            return update(unique);
        }
        let mut next = (**index).clone();
        if !update(&mut next) {
            return false;
        }
        if !index.shares_storage(&next) {
            *index = Arc::new(next);
        }
        true
    }

    fn shares_storage(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.motions, &other.motions)
            && Arc::ptr_eq(&self.structure, &other.structure)
            && Arc::ptr_eq(&self.masks, &other.masks)
            && self.objects.shares_rows(&other.objects)
            && self.relations.shares_rows(&other.relations)
            && std::ptr::eq(&*self.bindings, &*other.bindings)
            && std::ptr::eq(&*self.draw_groups, &*other.draw_groups)
            && match (&self.combined_parameters, &other.combined_parameters) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.object_start == b.object_start
                        && a.relation_start == b.relation_start
                        && Arc::ptr_eq(&a.structure, &b.structure)
                }
                _ => false,
            }
    }

    pub fn get(&self, r: &ObjectRef) -> Option<&ObjectInfo> {
        if matches!(
            r.kind,
            ObjectKind::MotionKey | ObjectKind::MotionTrack | ObjectKind::MotionEvent
        ) && let Some(rows) = self.motion_owner(r)
        {
            return Some(&rows.objects[rows.structure.slots[r]]);
        }
        self.structure
            .slots
            .get(r)
            .map(|&i| &self.objects[i])
            .or_else(|| {
                let combined = self.combined_parameters.as_ref()?;
                let slot = combined.structure.slots.get(r)?;
                self.objects.get(combined.object_start + slot)
            })
    }
    pub fn binding(&self, r: &ObjectRef) -> Option<&BindingInfo> {
        self.structure
            .binding_slots
            .get(r)
            .map(|&i| &self.bindings[i])
    }
    pub(crate) fn model_relations(&self) -> impl Iterator<Item = &Relation> {
        self.relations.iter()
    }

    pub fn relations(&self) -> impl Iterator<Item = &Relation> {
        self.relations
            .iter()
            .chain(
                self.motions
                    .iter()
                    .flat_map(|(_, rows)| rows.relations.iter()),
            )
            .chain(&self.masks.edges)
    }
    pub(crate) fn tree_objects(&self) -> impl Iterator<Item = &ObjectInfo> {
        self.structure
            .tree_slots
            .iter()
            .map(|&slot| &self.objects[slot])
    }
    pub fn parameter(&self, id: &str) -> &ParameterBindings {
        static EMPTY: std::sync::LazyLock<ParameterBindings> =
            std::sync::LazyLock::new(Default::default);
        self.structure.parameters.get(id).unwrap_or(&EMPTY)
    }
    pub fn outgoing(&self, r: &ObjectRef) -> impl Iterator<Item = &Relation> {
        let combined = self
            .combined_parameters
            .as_ref()
            .and_then(|rows| Some((rows.relation_start, rows.structure.outgoing.get(r)?)));
        let clips = if matches!(r.kind, ObjectKind::Motion | ObjectKind::MotionTrack) {
            self.motions.as_slice()
        } else {
            &[]
        };
        let motion = clips
            .iter()
            .filter_map(|(_, rows)| Some((&rows.relations, rows.structure.outgoing.get(r)?)));
        self.structure
            .outgoing
            .get(r)
            .into_iter()
            .flatten()
            .map(|&i| &self.relations[i])
            .chain(combined.into_iter().flat_map(move |(start, slots)| {
                slots.iter().map(move |&i| &self.relations[start + i])
            }))
            .chain(motion.flat_map(|(table, slots)| slots.iter().map(move |&i| &table[i])))
            .chain(self.masks.outgoing(r))
    }
    pub fn incoming(&self, r: &ObjectRef) -> impl Iterator<Item = &Relation> {
        let combined = self
            .combined_parameters
            .as_ref()
            .and_then(|rows| Some((rows.relation_start, rows.structure.incoming.get(r)?)));
        let clips = self.motions.as_slice();
        let motion = clips
            .iter()
            .filter_map(|(_, rows)| Some((&rows.relations, rows.structure.incoming.get(r)?)));
        self.structure
            .incoming
            .get(r)
            .into_iter()
            .flatten()
            .map(|&i| &self.relations[i])
            .chain(combined.into_iter().flat_map(move |(start, slots)| {
                slots.iter().map(move |&i| &self.relations[start + i])
            }))
            .chain(motion.flat_map(|(table, slots)| slots.iter().map(move |&i| &table[i])))
            .chain(self.masks.incoming(r))
    }
    /// Direct weighted geometry only. Zero-weight bindings are reference edges.
    pub fn skinning_targets(&self, bone: &ObjectRef) -> impl Iterator<Item = &ObjectRef> {
        self.incoming(bone)
            .filter(|edge| edge.kind == RelationKind::Skinning)
            .map(|edge| &edge.source)
            .filter(|source| matches!(source.kind, ObjectKind::Mesh | ObjectKind::Deformer))
    }

    pub fn name<'a>(&'a self, r: &'a ObjectRef) -> &'a str {
        self.get(r).map_or(&r.id, |i| &i.name)
    }
    pub(crate) fn set_presentation(
        &mut self,
        object: &ObjectRef,
        name: &str,
        enabled: Option<bool>,
    ) -> bool {
        let Some(&slot) = self.structure.slots.get(object) else {
            return false;
        };
        let name = if name.is_empty() { &object.id } else { name };
        if self.objects[slot].name != name || self.objects[slot].enabled != enabled {
            let info = &mut self.objects[slot];
            info.name = name.into();
            info.enabled = enabled;
        }
        true
    }

    pub(crate) fn set_name(&mut self, object: &ObjectRef, name: &str) -> bool {
        let enabled = self.get(object).and_then(|info| info.enabled);
        self.set_presentation(object, name, enabled)
    }

    pub(crate) fn refresh_draw_groups(&mut self, model: &Model) {
        let groups = zipzi_core::draw_order::resolved_groups(model);
        if groups.as_slice() != self.draw_groups.as_slice() {
            self.draw_groups = groups.into();
        }
    }

    pub fn draw_group(&self, mesh: &str) -> Option<ObjectRef> {
        self.draw_groups
            .iter()
            .find(|g| g.items.iter().any(|id| id == mesh))
            .map(|g| {
                if g.owner.is_empty() {
                    self.objects[0].reference.clone()
                } else {
                    ObjectRef::new(ObjectKind::Part, &g.owner)
                }
            })
    }
    pub fn influences_for(&self, target: &ObjectRef) -> Vec<&InfluencePath> {
        self.structure
            .parameters
            .values()
            .flat_map(|p| &p.indirect)
            .filter(|p| &p.target == target)
            .collect()
    }
}
