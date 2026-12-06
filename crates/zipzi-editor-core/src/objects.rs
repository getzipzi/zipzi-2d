//! One immutable, typed projection shared by document panels. Preview changes do not rebuild it.
mod bindings;
mod build;
mod context;
mod details;
mod expressions;
mod influences;
mod masks;
mod motions;
mod organization;
mod pose;
mod properties;
mod scene;
mod skeleton;
mod table;
mod types;

use properties::deformer_properties;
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
    /// A manual topology transfer preserves objects, bindings and relationships.
    /// Only these inspector counts can change; positions/UVs are not stored here.
    pub(crate) fn refresh_mesh_geometry_counts(
        &mut self,
        object: &ObjectRef,
        vertices: usize,
        triangles: usize,
    ) -> bool {
        if let Some(&slot) = self.structure.slots.get(object) {
            let properties = &mut self.objects[slot].properties;
            properties["vertices"] = vertices.into();
            properties["triangles"] = triangles.into();
            return true;
        }
        false
    }
    pub fn get(&self, r: &ObjectRef) -> Option<&ObjectInfo> {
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
    pub fn relations(&self) -> impl Iterator<Item = &Relation> {
        self.relations.iter().chain(&self.masks.edges)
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
        self.structure
            .outgoing
            .get(r)
            .into_iter()
            .flatten()
            .map(|&i| &self.relations[i])
            .chain(combined.into_iter().flat_map(move |(start, slots)| {
                slots.iter().map(move |&i| &self.relations[start + i])
            }))
            .chain(self.masks.outgoing(r))
    }
    pub fn incoming(&self, r: &ObjectRef) -> impl Iterator<Item = &Relation> {
        let combined = self
            .combined_parameters
            .as_ref()
            .and_then(|rows| Some((rows.relation_start, rows.structure.incoming.get(r)?)));
        self.structure
            .incoming
            .get(r)
            .into_iter()
            .flatten()
            .map(|&i| &self.relations[i])
            .chain(combined.into_iter().flat_map(move |(start, slots)| {
                slots.iter().map(move |&i| &self.relations[start + i])
            }))
            .chain(self.masks.incoming(r))
    }
    pub fn name<'a>(&'a self, r: &'a ObjectRef) -> &'a str {
        self.get(r).map_or(&r.id, |i| &i.name)
    }
    /// Control drags only change pose data, never bindings or relationships.
    /// Refresh the inspector payload without rebuilding the influence graph.
    pub(crate) fn refresh_deformer(&mut self, model: &Model, object: &ObjectRef) {
        if let Some(transform) = model.transform(&object.id) {
            if let Some(&slot) = self.structure.slots.get(object) {
                self.objects[slot].properties = deformer_properties(transform);
            }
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

mod references;

#[path = "objects/resources.rs"]
mod resources;
