use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use super::drawing::DrawGroup;
use crate::evaluation::{EvaluationModel, GridAxes};

use crate::types::{Status, Vec2};

pub(super) use zipzi_eval::grid::BlendSelectionInput;
#[derive(Debug, Clone)]
pub(super) struct SelectionAxis {
    pub parameter: usize,
    pub keys: Vec<f32>,
    pub epsilon: f32,
}

#[derive(Debug, Clone)]
pub(super) struct StaticGeometry {
    pub(super) frames: Vec<(usize, Arc<[Vec2]>)>,
    pub(super) uvs: Arc<[Vec2]>,
    pub(super) indices: Arc<[u32]>,
    // Only deformed meshes need the ID index. A different vertex order
    // creates a new evaluation layout even when the vertex count is unchanged.
    vertex_slots: OnceLock<HashMap<crate::VertexId, usize>>,
}

impl StaticGeometry {
    pub(super) fn vertex_slots(&self, mesh: &crate::Mesh) -> &HashMap<crate::VertexId, usize> {
        self.vertex_slots.get_or_init(|| index_vertices(mesh))
    }
}

pub(super) fn index_vertices(mesh: &crate::Mesh) -> HashMap<crate::VertexId, usize> {
    mesh.vertex_ids
        .iter()
        .copied()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct GlueVertexSlots {
    pub a: usize,
    pub b: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum SpaceParent {
    Model,
    Transform(usize),
    Bone(usize),
}
impl SpaceParent {
    pub fn transform(self) -> Option<usize> {
        match self {
            Self::Transform(slot) => Some(slot),
            _ => None,
        }
    }
}

/// Immutable evaluation inputs, owned by the document and invalidated by structural edits.
#[derive(Debug, Clone)]
pub struct PreparedEvaluation {
    pub(crate) rig: Option<Arc<crate::skeleton::PreparedRig>>,
    pub(super) layout: Arc<EvaluationLayout>,
    pub(super) group_bounds: Arc<[(i32, i32)]>,
}

/// Only the layout is cached. Read visibility and selection results from the
/// current frame, including during pose-only edits and animation replay.
#[derive(Debug, Default)]
pub(super) struct BoneVisibility {
    pub part: Option<usize>,
    pub domains: Vec<usize>,
}

/// Mesh topology, selection grids and draw ordering are independent of bone setup values.
#[derive(Debug)]
pub(super) struct EvaluationLayout {
    geometry_targets: std::sync::OnceLock<zipzi_eval::model::GeometryTargets>,
    pub(super) scene: Arc<crate::document::SceneProjection>,
    pub(super) parts: Vec<String>,
    pub(super) part_slots: HashMap<String, usize>,
    pub(super) part_parents: Vec<Option<usize>>,
    pub(super) transforms: Vec<String>,
    pub(super) warp_skins: Vec<Option<zipzi_eval::skinning::PreparedSkinning>>,
    pub(super) transform_parents: Vec<(Option<usize>, SpaceParent)>,
    pub(super) mesh_parents: Vec<(Option<usize>, SpaceParent)>,
    pub(super) assets: HashMap<String, usize>,
    pub(super) meshes: HashMap<String, usize>,
    pub(super) groups: Vec<DrawGroup>,
    pub(super) order_count: usize,
    pub(super) offscreen_slots: HashMap<String, usize>,
    pub(super) geometry: Vec<StaticGeometry>,
    pub(super) selections: Vec<Vec<SelectionAxis>>,
    pub(super) mesh_selections: Vec<Option<usize>>,
    pub(super) scene_selections: HashMap<String, usize>,
    pub(super) graph: Arc<zipzi_eval::GeometryOrder>,
    pub(super) shape_selections: HashMap<String, Vec<(String, usize)>>,
    pub(super) bone_slots: Arc<HashMap<String, usize>>,
    /// Absent for an all-enabled bone forest with no Warp or visibility inputs.
    pub(super) bone_visibility: Option<Box<[BoneVisibility]>>,
    pub(super) bone_selections: Vec<(usize, String, usize)>,
    pub(super) blend_selections: Vec<BlendSelectionInput>,
    /// Active delta applications in authoring order. Only IDs and weight
    /// slots are cached, so a payload-only edit can reuse this layout.
    delta_targets: HashMap<String, Vec<(String, usize)>>,
    pub(super) glue_vertices: Vec<Vec<Option<GlueVertexSlots>>>,
}
impl EvaluationLayout {
    pub(super) fn shape_tables<'a>(
        &'a self,
        doc: &'a impl EvaluationModel,
        target: &str,
        selections: &'a [super::selection::Selection],
    ) -> impl Iterator<
        Item = (
            zipzi_eval::shape::ShapeColumns<'a>,
            &'a super::selection::Selection,
        ),
    > + 'a {
        self.shape_selections
            .get(target)
            .into_iter()
            .flatten()
            .filter_map(move |(id, slot)| {
                Some((doc.scene_samples(id)?.columns()?, &selections[*slot]))
            })
    }
    pub(super) fn deltas<'a>(
        &'a self,
        doc: &'a impl EvaluationModel,
        target: &str,
    ) -> impl Iterator<Item = (&'a str, &'a crate::DeltaKeyforms, usize)> {
        self.delta_targets
            .get(target)
            .into_iter()
            .flatten()
            .map(move |(id, slot)| {
                let rows = doc.delta_rows(id).expect("prepared delta source");
                (id.as_str(), rows.rows, *slot)
            })
    }
}
impl PreparedEvaluation {
    pub fn geometry_targets(
        &self,
        doc: &impl EvaluationModel,
    ) -> &zipzi_eval::model::GeometryTargets {
        self.layout.geometry_targets.get_or_init(|| {
            zipzi_eval::model::GeometryTargets::new(
                doc.rig(),
                doc.mesh_order().iter().map(|id| doc.get_mesh(id).unwrap()),
            )
        })
    }
    pub(crate) fn with_rig(&self, rig: crate::skeleton::PreparedRig) -> Self {
        Self {
            rig: Some(Arc::new(rig)),
            ..self.clone()
        }
    }

    pub(crate) fn refresh_draw_group_bounds(&mut self, doc: &impl EvaluationModel) {
        self.group_bounds = crate::draw_order::resolved_groups(doc)
            .iter()
            .map(|group| (group.min_order, group.max_order))
            .collect();
    }

    pub(crate) fn new(doc: &impl EvaluationModel) -> Result<Self, Status> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = crate::benchmark::span("core.prepare_evaluation");
        let assets: HashMap<_, _> = doc
            .asset_order()
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let mut geometry = Vec::new();
        for id in doc.mesh_order() {
            let mesh = doc.get_mesh(id).unwrap();
            let uvs = mesh.uvs.clone();
            let mut indices = Vec::new();
            doc.render_indices_into(id, &mut indices)?;
            let frames = mesh
                .sequence
                .iter()
                .flat_map(|s| &s.frames)
                .map(|f| {
                    let page = assets
                        .get(&f.asset)
                        .ok_or_else(|| Status::error("MISSING_SEQUENCE_IMAGE", &f.asset))?;
                    Ok((*page, f.uvs.clone().into()))
                })
                .collect::<Result<_, Status>>()?;
            geometry.push(StaticGeometry {
                vertex_slots: OnceLock::new(),
                frames,
                uvs: uvs.into(),
                indices: indices.into(),
            });
        }
        let transforms = doc.transform_order().to_vec();
        let parts = doc.sorted_parts();
        let part_slots: HashMap<_, _> = parts
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let transform_slots: HashMap<_, _> = transforms
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let part_parents = parts
            .iter()
            .map(|id| {
                part_slots
                    .get(&doc.get_part(id).unwrap().parent_id)
                    .copied()
            })
            .collect();
        let rig = doc
            .shared_rig()
            .map(|rig| crate::skeleton::PreparedRig::new(doc, rig).map(Arc::new))
            .transpose()?;
        let bone_slots = rig
            .as_ref()
            .map(|r| r.bone_tree().indices().clone())
            .unwrap_or_default();
        let graph = match &rig {
            Some(r) => r.bone_tree().shared_geometry(),
            None => Arc::new(zipzi_eval::GeometryOrder::from_model(
                std::iter::empty(),
                transforms.iter().map(|id| doc.get_transform(id).unwrap()),
            )?),
        };
        let parents = |part: &str, parent: Option<&crate::SpaceParentId>| {
            let space = match parent {
                None => SpaceParent::Model,
                Some(crate::SpaceParentId::Warp(id)) => SpaceParent::Transform(
                    *transform_slots
                        .get(id)
                        .ok_or_else(|| Status::error("MISSING_TRANSFORM", id))?,
                ),
                Some(crate::SpaceParentId::Bone(id)) => SpaceParent::Bone(
                    *bone_slots
                        .get(id.as_str())
                        .ok_or_else(|| Status::error("MISSING_BONE", id))?,
                ),
            };
            Ok((part_slots.get(part).copied(), space))
        };
        let warp_skins = transforms
            .iter()
            .map(|id| {
                zipzi_eval::skinning::PreparedSkinning::warp(
                    doc.get_transform(id).unwrap(),
                    &bone_slots,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let transform_parents = transforms
            .iter()
            .map(|id| {
                let t = doc.get_transform(id).unwrap();
                parents(t.part(), t.parent_id.as_ref())
            })
            .collect::<Result<_, _>>()?;
        let mesh_parents = doc
            .mesh_order()
            .iter()
            .map(|id| {
                let m = doc.get_mesh(id).unwrap();
                parents(&m.part_id, m.parent_id.as_ref())
            })
            .collect::<Result<_, _>>()?;
        let meshes: HashMap<_, _> = doc
            .mesh_order()
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let order_slots: HashMap<_, _> = doc
            .mesh_order()
            .iter()
            .chain(doc.part_order())
            .chain(std::iter::once(&String::new()))
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let offscreen_slots: HashMap<_, _> = doc
            .offscreen_order()
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let resolved_groups = crate::draw_order::resolved_groups(doc);
        let group_bounds = resolved_groups
            .iter()
            .map(|group| (group.min_order, group.max_order))
            .collect();
        let groups = super::drawing::prepare_groups(
            doc,
            &resolved_groups,
            &meshes,
            &part_slots,
            &order_slots,
            &offscreen_slots,
        );
        let parameter_slots: HashMap<_, _> = doc
            .parameter_order()
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        // Identical axis grids sample the same normalized parameters. Intern
        // them once per document, including their axis order and float bits.
        let mut selections = Vec::new();
        let mut selection_slots = HashMap::new();
        let mut intern = |axes: GridAxes<'_>| {
            let key: Vec<(usize, Vec<u32>)> = match axes {
                GridAxes::Binding(axes) => crate::function::GridLayout::new(axes)
                    .active()
                    .map(|axis| {
                        (
                            parameter_slots[axis.parameter_id.as_str()],
                            axis.keys.iter().map(|v| v.to_bits()).collect(),
                        )
                    })
                    .collect(),
                GridAxes::Function(axes, call) => crate::function::GridLayout::new(axes)
                    .active()
                    .map(|axis| {
                        (
                            parameter_slots[call.arguments[&axis.id]
                                .input()
                                .expect("projected binding input")],
                            axis.samples.iter().map(|s| s.value.to_bits()).collect(),
                        )
                    })
                    .collect(),
            };
            if key.is_empty() {
                return None;
            }
            Some(*selection_slots.entry(key).or_insert_with_key(|key| {
                let slot = selections.len();
                selections.push(
                    key.iter()
                        .map(|(parameter, bits)| SelectionAxis {
                            parameter: *parameter,
                            keys: bits.iter().map(|&v| f32::from_bits(v)).collect(),
                            epsilon: 0.1f32.powi(
                                doc.control_domain(&doc.parameter_order()[*parameter])
                                    .unwrap()
                                    .decimal_places,
                            ),
                        })
                        .collect(),
                );
                slot
            }))
        };
        let mesh_selections = doc
            .mesh_order()
            .iter()
            .map(|id| intern(doc.mesh_rows(id)?.axes))
            .collect();
        let mut scene_selections = HashMap::new();
        let mut bone_selections = Vec::new();
        let mut bone_visibility: Vec<_> = doc
            .rig()
            .into_iter()
            .flat_map(|rig| {
                rig.bones.iter().map(|b| BoneVisibility {
                    part: if b.part_visibility {
                        rig.bone_part(&b.id)
                            .and_then(|part| part_slots.get(part))
                            .copied()
                    } else {
                        None
                    },
                    domains: Vec::new(),
                })
            })
            .collect();
        let mut shape_selections = HashMap::<String, Vec<(String, usize)>>::new();
        for id in doc.scene_binding_order() {
            let layout = doc.scene_layout(id).unwrap();
            if let Some(slot) = intern(layout.axes) {
                if layout.bone || transform_slots.contains_key(layout.target) {
                    shape_selections
                        .entry(layout.target.to_owned())
                        .or_default()
                        .push((id.clone(), slot));
                    if layout.bone {
                        let bone = bone_slots[layout.target];
                        if doc
                            .scene_samples(id)
                            .and_then(|s| s.columns())
                            .is_some_and(|c| c.domain)
                        {
                            let domains = &mut bone_visibility[bone].domains;
                            if !domains.contains(&slot) {
                                domains.push(slot);
                            }
                        }
                        bone_selections.push((bone, id.clone(), slot));
                    }
                } else {
                    scene_selections.insert(layout.target.to_owned(), slot);
                }
            }
        }
        for id in doc.glue_order() {
            if let Some(slot) = doc
                .glue_view(id)
                .unwrap()
                .binding
                .and_then(|(axes, _)| intern(axes))
            {
                scene_selections.insert(id.clone(), slot);
            }
        }
        // Bindings sharing a key table, constraints and mix have identical weights.
        // Resolve their parameter IDs once, retaining declaration order.
        let mut blend_selections = Vec::new();
        let mut blend_slots = HashMap::new();
        let mut delta_targets = HashMap::<String, Vec<(String, usize)>>::new();
        for id in doc.blend_binding_order() {
            let binding = doc.delta_rows(id).unwrap();
            let Some(table_id) = binding.table else {
                continue;
            };
            let table = doc.get_blend_key_table(table_id).unwrap();
            if table.parameter_id.is_empty()
                || table.keys.is_empty()
                || binding.constraints.iter().any(|id| {
                    let c = doc.get_blend_constraint(id).unwrap();
                    c.parameter_id.is_empty() || c.keys.is_empty()
                })
            {
                continue;
            }
            let key = (
                table_id.to_owned(),
                binding.constraints.to_vec(),
                binding.mix,
            );
            let slot = *blend_slots.entry(key).or_insert_with(|| {
                let slot = blend_selections.len();
                blend_selections.push(BlendSelectionInput {
                    mix: binding.mix,
                    parameter: parameter_slots[table.parameter_id.as_str()],
                    keys: table.keys.clone(),
                    base_key: table.base_key_idx,
                    constraints: binding
                        .constraints
                        .iter()
                        .map(|id| {
                            let constraint = doc.get_blend_constraint(id).unwrap();
                            (
                                parameter_slots[constraint.parameter_id.as_str()],
                                constraint.clone(),
                            )
                        })
                        .collect(),
                });
                slot
            });
            delta_targets
                .entry(binding.target.to_owned())
                .or_default()
                .push((id.clone(), slot));
        }
        let spatial_only = transforms.is_empty()
            && doc
                .rig()
                .is_none_or(|rig| rig.bones.iter().all(|b| b.enabled))
            && bone_visibility
                .iter()
                .all(|v| v.part.is_none() && v.domains.is_empty());
        let layout = EvaluationLayout {
            geometry_targets: Default::default(),
            scene: doc.scene_projection(),
            glue_vertices: doc
                .glue_order()
                .iter()
                .map(|id| {
                    let glue = doc.glue_view(id).unwrap();
                    glue.pairs
                        .iter()
                        .map(|pair| {
                            Some(GlueVertexSlots {
                                a: doc.vertex_slot(glue.mesh_a_id, pair.vertex_a?)?,
                                b: doc.vertex_slot(glue.mesh_b_id, pair.vertex_b?)?,
                            })
                        })
                        .collect()
                })
                .collect(),
            parts,
            part_slots,
            part_parents,
            warp_skins,
            transform_parents,
            mesh_parents,
            transforms,
            assets,
            meshes,
            order_count: order_slots.len(),
            offscreen_slots,
            groups,
            geometry,
            selections,
            mesh_selections,
            scene_selections,
            shape_selections,
            graph,
            bone_slots,
            bone_visibility: (!spatial_only).then(|| bone_visibility.into_boxed_slice()),
            bone_selections,
            blend_selections,
            delta_targets,
        };
        Ok(Self {
            rig,
            layout: Arc::new(layout),
            group_bounds,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::state::{DocumentState, OwnedDocument};
    use crate::{Mesh, Vec2};

    #[test]
    fn deform_index_follows_topology_and_reuses_position_only_edits() {
        let id = "aa000000-0000-4000-8000-000000000001";
        let positions = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)];
        let doc = DocumentState::from_owned(OwnedDocument {
            id: "aa000000-0000-4000-8000-000000000002".into(),
            meshes: vec![Mesh {
                id: id.into(),
                runtime_id: "mesh".into(),
                vertex_ids: vec![42, 7, 99],
                uvs: positions.clone(),
                base_positions: positions,
                triangles: vec![[42, 7, 99]],
                ..Default::default()
            }],
            ..Default::default()
        })
        .unwrap();
        let geometry = &doc.prepared_evaluation().unwrap().layout.geometry[0];
        assert!(geometry.vertex_slots.get().is_none());
        let mut mesh = doc.mesh(id).unwrap().clone();
        let original = geometry.vertex_slots(&mesh);
        assert_eq!(original[&7], 1);
        mesh.base_positions[0].x = -1.;
        let mut edit = doc.builder();
        edit.replace_mesh(mesh.clone()).unwrap();
        let moved = edit.freeze().unwrap().state;
        let cached = &moved.prepared_evaluation().unwrap().layout.geometry[0];
        assert!(std::ptr::eq(original, cached.vertex_slots(&mesh)));
        mesh.vertex_ids.swap(0, 1);
        let mut edit = moved.builder();
        edit.replace_mesh(mesh.clone()).unwrap();
        let reordered = edit.freeze().unwrap().state;
        let fresh = &reordered.prepared_evaluation().unwrap().layout.geometry[0];
        assert!(fresh.vertex_slots.get().is_none());
        assert_eq!(fresh.vertex_slots(&mesh)[&7], 0);
        assert_eq!(original[&7], 1);
    }
}
