//! Immutable canvas objects and pixel-aware picking, paired with the displayed frame.
mod alpha;
mod controls;
mod geometry;
mod hit;
mod scene;
mod texture_coverage;

#[cfg(test)]
mod tests;

use crate::{ModelPoint, ObjectKind as K, ObjectRef, SceneSnapshot};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(crate) use geometry::barycentric;
pub use geometry::{bounds, distance2, segment_distance2};
pub(crate) use scene::{CanvasBone, CanvasSkeleton};

pub const PICK_ALPHA: f32 = 1. / 255.;
pub use crate::canvas_style::POINT_HIT_RADIUS as CONTROL_RADIUS;

#[derive(Clone, Debug)]
pub struct MeshGeometry {
    pub id: String,
    pub vertices: Vec<(u32, ModelPoint)>,
    pub triangles: Arc<[[u32; 3]]>,
    /// Stable vertex slots, shared with all frames using the same topology.
    pub edges: Arc<[(usize, usize)]>,
    pub bounds: Option<[f32; 4]>,
    boundary_edges: Arc<[(usize, usize)]>,
}

impl MeshGeometry {
    pub fn boundary(&self) -> impl Iterator<Item = (ModelPoint, ModelPoint)> + '_ {
        self.boundary_edges
            .iter()
            .filter_map(|&(a, b)| Some((self.vertices.get(a)?.1, self.vertices.get(b)?.1)))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlKind {
    Warp,
    Rotation,
    Glue,
}
#[derive(Clone, Debug)]
pub struct ControlGeometry {
    pub object: ObjectRef,
    pub kind: ControlKind,
    pub points: Vec<ModelPoint>,
    /// Scale-independent rotation direction, separate from translated control points.
    pub rotation_axis: Option<crate::ModelVector>,
    /// Editor-only base length; pose/inherited scale and camera zoom apply at presentation.
    pub rotation_bone_length: f32,
    /// Authored baseline scale; separates coordinate conversion from subsequent deformation.
    pub rotation_bone_reference_scale: f32,
    pub edges: Arc<[(usize, usize)]>,
    pub enabled: bool,
    /// Editor display only. Hidden controls still supply their children's coordinate space.
    pub visible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ComponentRef {
    pub object: ObjectRef,
    /// Stable VertexId for meshes, point index for deformer controls.
    pub id: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HitTarget {
    Object(ObjectRef),
    Component(ComponentRef),
    RotationHandle(ObjectRef),
    DeformerHandle(ObjectRef, crate::DeformerHandle),
}
impl HitTarget {
    pub fn object(&self) -> &ObjectRef {
        match self {
            Self::Object(r) | Self::RotationHandle(r) | Self::DeformerHandle(r, _) => r,
            Self::Component(c) => &c.object,
        }
    }
}
#[derive(Clone, Debug)]
pub struct PickCandidate {
    pub object: ObjectRef,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct CanvasScene {
    /// Unchanged meshes can be shared without rewriting an older frame's pose.
    pub meshes: Arc<[Arc<MeshGeometry>]>,
    pub controls: Vec<ControlGeometry>,
    pub(crate) skeleton: Arc<scene::CanvasSkeleton>,
    pub index: Arc<crate::CanvasObjectIndex>,
    pub source: SceneSnapshot,
    parameter_values: Arc<zipzi_core::PreviewValues>,
    beziers: HashMap<String, Arc<crate::warp_bezier::LazyBezierGeometry>>,
    mesh_slots: Arc<HashMap<String, usize>>,
    control_slots: Arc<HashMap<String, usize>>,
    texture_slots: HashMap<String, usize>,
    visible_meshes: HashSet<String>,
    pub(crate) isolation_scope: Option<Arc<HashSet<ObjectRef>>>,
    pub(crate) topology: Arc<crate::canvas_topology::CanvasTopology>,
    glue_operations: Arc<[zipzi_core::evaluation::GlueOperation]>,
    pub(crate) glue_map: Arc<crate::mesh_edit::GlueMap>,
}
impl CanvasScene {
    /// Evaluated parameter values belong to this immutable pose, including retained frames.
    pub(crate) fn parameter_values(&self) -> &zipzi_core::PreviewValues {
        &self.parameter_values
    }
    pub(crate) fn in_isolation_scope(&self, object: &ObjectRef) -> bool {
        self.isolation_scope
            .as_ref()
            .is_none_or(|scope| scope.contains(object))
    }
    pub(crate) fn isolate(&self, mut scope: Arc<HashSet<ObjectRef>>) -> Self {
        let mut scene = self.clone();
        for glue in self.topology.glues.iter() {
            if !scope.contains(&glue.object)
                && scope.contains(&ObjectRef::new(K::Mesh, &glue.mesh_a))
                && scope.contains(&ObjectRef::new(K::Mesh, &glue.mesh_b))
            {
                Arc::make_mut(&mut scope).insert(glue.object.clone());
            }
        }
        scene
            .visible_meshes
            .retain(|id| scope.contains(&ObjectRef::new(K::Mesh, id)));
        for control in &mut scene.controls {
            control.visible &= scope.contains(&control.object);
        }
        scene.isolation_scope = Some(scope);
        scene
    }
    pub(crate) fn bezier(&self, id: &str) -> Option<&crate::warp_bezier::BezierGeometry> {
        self.beziers.get(id).and_then(|b| b.get(self))
    }
    pub(crate) fn control(&self, id: &str) -> Option<&ControlGeometry> {
        self.control_slots.get(id).map(|&i| &self.controls[i])
    }
    pub fn mesh(&self, id: &str) -> Option<&MeshGeometry> {
        self.mesh_slots.get(id).map(|&i| self.meshes[i].as_ref())
    }
    pub fn mesh_visible(&self, id: &str) -> bool {
        self.visible_meshes.contains(id)
    }
    pub(crate) fn glue_driven_vertices<'a>(
        &'a self,
        mesh: &'a str,
    ) -> impl Iterator<Item = u32> + 'a {
        self.glue_operations
            .iter()
            .filter(|op| op.mesh_a != op.mesh_b || op.vertex_a != op.vertex_b)
            .flat_map(move |op| {
                [
                    (op.mesh_a == mesh && op.amount_a != 0.).then_some(op.vertex_a),
                    (op.mesh_b == mesh && op.amount_b != 0.).then_some(op.vertex_b),
                ]
                .into_iter()
                .flatten()
            })
    }
    pub fn ancestors(&self, object: &ObjectRef) -> &[ObjectRef] {
        self.index.ancestors.get(object).map_or(&[], Vec::as_slice)
    }
    pub fn member_meshes(&self, object: &ObjectRef) -> Vec<&MeshGeometry> {
        if object.kind == K::Mesh {
            return self
                .mesh(&object.id)
                .filter(|_| self.mesh_visible(&object.id))
                .into_iter()
                .collect();
        }
        let target = if object.kind == K::Offscreen {
            self.index
                .get(object)
                .map(|info| info.part_id.as_str())
                .map(|id| ObjectRef::new(K::Part, id))
        } else {
            Some(object.clone())
        };
        self.meshes
            .iter()
            .filter(|m| {
                self.mesh_visible(&m.id)
                    && target.as_ref().is_some_and(|r| {
                        self.ancestors(&ObjectRef::new(K::Mesh, &m.id)).contains(r)
                    })
            })
            .map(Arc::as_ref)
            .collect()
    }
    /// Bounds for fitting mesh artwork that samples visible texels.
    pub fn content_bounds(&self) -> Option<[f32; 4]> {
        let mut result: Option<[f32; 4]> = None;
        let mut texture_has_nonzero_alpha = HashMap::new();
        for drawable in &self.source.viewport_frame.drawables {
            if !drawable.renderable
                || drawable.indices.is_empty()
                || !self.mesh_visible(&drawable.id)
            {
                continue;
            }
            let Some(b) = self.mesh(&drawable.id).and_then(|mesh| mesh.bounds) else {
                continue;
            };
            let Some(&slot) = self.texture_slots.get(&drawable.texture_asset_id) else {
                continue;
            };
            if !*texture_has_nonzero_alpha.entry(slot).or_insert_with(|| {
                self.source.textures[slot]
                    .rgba
                    .chunks_exact(4)
                    .any(|pixel| pixel[3] != 0)
            }) {
                continue;
            }
            if !texture_coverage::samples_alpha(drawable, &self.source.textures[slot]) {
                continue;
            }
            result = Some(match result {
                None => b,
                Some([x0, y0, x1, y1]) => [x0.min(b[0]), y0.min(b[1]), x1.max(b[2]), y1.max(b[3])],
            });
        }
        result
    }
}
