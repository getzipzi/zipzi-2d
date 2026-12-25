//! Immutable scene construction and reuse of position, topology, and appearance data.
use super::alpha::MeshPickingLookup;
use super::{CanvasScene, ControlGeometry, ControlKind, MeshGeometry, PICK_ALPHA, bounds};
use crate::{Document, ModelPoint, ObjectKind as K, ObjectRef, SceneSnapshot};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use zipzi_core::evaluation::{EvaluatedRigPose, GlueOperation, RenderCommand};
use zipzi_core::skeleton::{BoneConstraintEffect, RigPoseInput};

#[derive(Default, Debug)]
pub(crate) struct CanvasSkeleton {
    pub(crate) paths: Vec<crate::constraint_paths::CanvasPath>,
    pub(crate) path_inputs: HashMap<String, HashMap<String, zipzi_core::skeleton::BoneWorld>>,
    pub(crate) skin_worlds: HashMap<String, zipzi_core::skeleton::BoneWorld>,
    pub(crate) worlds: HashMap<String, zipzi_core::skeleton::BoneWorld>,
    pub(crate) bones: Vec<CanvasBone>,
    pub(crate) hidden_locals: HashMap<String, zipzi_core::skeleton::BoneLocal>,
    /// Setup selection resolved by the same rig evaluator as the artwork.
    pub(crate) slots: HashMap<String, (ObjectRef, Option<String>)>,
}
#[derive(Debug)]
pub(crate) struct CanvasBone {
    pub parent_id: Option<String>,
    pub object: ObjectRef,
    pub local: zipzi_core::skeleton::BoneLocal,
    pub length: f32,
    pub origin: ModelPoint,
    pub tip: ModelPoint,
    pub display: zipzi_core::skeleton::BoneDisplay,
    pub icon_angle: f32,
    pub icon_order: usize,
    pub body_order: usize,
    pub constraint_effect: BoneConstraintEffect,
    pub foreground: bool,
}

impl CanvasSkeleton {
    pub(crate) fn path_for(
        &self,
        record: &zipzi_core::skeleton::RigConstraint,
    ) -> Option<&crate::constraint_paths::CanvasPath> {
        self.paths
            .iter()
            .find(|p| p.constraint.as_deref() == Some(&record.id))
            .or_else(|| {
                self.paths
                    .iter()
                    .find(|p| p.constraint.is_none() && p.slot == record.target)
            })
    }

    fn capture(
        model: &zipzi_core::state::DocumentState,
        frame: &zipzi_core::DrawableFrame,
    ) -> Self {
        let inputs: HashMap<_, _> = frame
            .parameters
            .iter()
            .map(|p| (p.id.as_str(), p.requested))
            .collect();
        Self::for_parameters(model, |id| inputs.get(id).copied())
    }

    pub(crate) fn for_parameters(
        model: &zipzi_core::state::DocumentState,
        value: impl Fn(&str) -> Option<f32>,
    ) -> Self {
        let (Some(rig), Ok(Some(prepared))) = (model.rig(), model.prepared_rig()) else {
            return Self::default();
        };
        let sampled = rig.bones.iter().any(|b| b.surface_anchor.is_some())
            || model.scene_binding_order().iter().any(|id| {
                matches!(
                    model.scene_binding(id).map(|binding| &binding.track),
                    Some(zipzi_core::SceneTrack::Bone { .. })
                )
            });
        let locals = sampled
            .then(|| zipzi_core::evaluation::sample_bone_base(model, value))
            .and_then(Result::ok);
        let pose = RigPoseInput {
            locals: locals.as_deref(),
            ..Default::default()
        };
        let Ok(displayed) = prepared.pose_with_paths(pose) else {
            return Self::default();
        };
        let Ok(effects) = prepared.bone_constraint_effects(pose) else {
            return Self::default();
        };
        Self::from_pose(
            rig,
            prepared,
            &displayed.worlds,
            &displayed.skin_worlds,
            locals
                .as_deref()
                .unwrap_or_else(|| prepared.bone_tree().setup()),
            &effects,
            &displayed.slot_members,
            displayed.paths,
        )
    }

    pub(crate) fn from_evaluated(
        model: &zipzi_core::state::DocumentState,
        pose: &EvaluatedRigPose,
    ) -> Self {
        let (Some(rig), Ok(Some(prepared))) = (model.rig(), model.prepared_rig()) else {
            return Self::default();
        };
        Self::from_pose(
            rig,
            prepared,
            &pose.worlds,
            &pose.skin_worlds,
            &pose.locals,
            &pose.constraint_effects,
            &pose.slot_members,
            pose.paths.clone().unwrap_or_default(),
        )
    }

    fn from_pose(
        rig: &zipzi_core::skeleton::Skeleton,
        prepared: &zipzi_core::skeleton::PreparedRig,
        worlds: &[zipzi_core::skeleton::BoneWorld],
        skin: &[zipzi_core::skeleton::BoneWorld],
        locals: &[zipzi_core::skeleton::BoneLocal],
        effects: &[BoneConstraintEffect],
        selected: &[Option<usize>],
        posed_paths: Vec<zipzi_core::skeleton::PosedControlPath>,
    ) -> Self {
        let point = |[x, y]: [f64; 2]| ModelPoint {
            x: x as f32,
            y: y as f32,
        };
        let ik_targets: HashSet<_> = rig
            .constraints
            .iter()
            .filter(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Ik { .. }))
            .map(|c| c.target.as_str())
            .collect();
        let mut icon_order = vec![0; rig.bones.len()];
        for (rank, &index) in prepared.bone_tree().preorder().iter().rev().enumerate() {
            icon_order[index] = rank;
        }
        let mut hidden_locals = HashMap::new();
        let bones = rig
            .bones
            .iter()
            .zip(worlds)
            .enumerate()
            .filter_map(|(body_order, (bone, world))| {
                let display = rig.bone_display.get(&bone.id).cloned().unwrap_or_default();
                if display.hidden {
                    hidden_locals.insert(bone.id.clone(), locals[body_order]);
                    return None;
                }
                let local = locals[body_order];
                // A custom glyph keeps its orientation through a local X reflection or collapse.
                let [x, y] =
                    if local.scale_x > 0. || (display.icon.is_empty() && local.scale_x < 0.) {
                        world.x_axis
                    } else if local.scale_x < 0. {
                        world.x_axis.map(|v| -v)
                    } else {
                        prepared
                            .bone_tree()
                            .world_for_local(
                                body_order,
                                zipzi_core::skeleton::BoneLocal {
                                    scale_x: 1.,
                                    ..local
                                },
                                worlds,
                            )
                            .x_axis
                    };
                Some(CanvasBone {
                    parent_id: bone.parent_id.clone(),
                    object: ObjectRef::new(K::Bone, &bone.id),
                    local,
                    length: bone.length,
                    origin: point(world.origin),
                    tip: point(world.point([f64::from(bone.length), 0.])),
                    icon_angle: (-y).atan2(x) as f32 - display.icon_rotation.to_radians(),
                    icon_order: icon_order[body_order],
                    body_order,
                    constraint_effect: effects[body_order],
                    foreground: ik_targets.contains(bone.id.as_str()) || display.icon == "ik",
                    display,
                })
            })
            .collect();
        let mut path_inputs = HashMap::new();
        let paths = posed_paths
            .into_iter()
            .filter_map(|path| {
                if let Some(constraint) = &path.constraint {
                    path_inputs.insert(
                        constraint.clone(),
                        path.bone_worlds
                            .iter()
                            .map(|(&i, &w)| (rig.bones[i].id.clone(), w))
                            .collect(),
                    );
                }
                let i = path.slot;
                let slot = &rig.slots[i];
                let member = slot.members.get(selected.get(i).copied().flatten()?)?;
                let zipzi_core::skeleton::ControlKind::Path {
                    closed,
                    constant_speed,
                    lengths,
                } = &member.control()?.kind
                else {
                    return None;
                };
                Some(crate::constraint_paths::CanvasPath::new(
                    path.constraint,
                    slot.id.clone(),
                    member.target_id().into(),
                    path.points,
                    *closed,
                    *constant_speed,
                    lengths,
                ))
            })
            .collect();
        let slots = rig
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mesh = selected
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|index| s.members.get(index)?.mesh_id())
                    .map(str::to_owned);
                (s.id.clone(), (ObjectRef::new(K::Bone, &s.bone_id), mesh))
            })
            .collect();
        let worlds = rig
            .bones
            .iter()
            .map(|b| b.id.clone())
            .zip(worlds.iter().copied())
            .collect();
        Self {
            paths,
            path_inputs,
            skin_worlds: rig
                .bones
                .iter()
                .zip(skin)
                .map(|(b, w)| (b.id.clone(), *w))
                .collect(),
            bones,
            hidden_locals,
            slots,
            worlds,
        }
    }
}

impl CanvasScene {
    fn capture_parameter_values(
        source: &SceneSnapshot,
        previous: Option<&Self>,
    ) -> Arc<zipzi_core::PreviewValues> {
        if let Some(previous) = previous
            && previous.source.viewport_frame.parameters == source.viewport_frame.parameters
        {
            return previous.parameter_values.clone();
        }
        Arc::new(
            source
                .viewport_frame
                .parameters
                .iter()
                .map(|p| (p.id.clone(), p.value))
                .collect(),
        )
    }
    /// Change control geometry only; the artwork and Glue preview keep the final pose.
    pub(crate) fn with_original_points(
        &self,
        model: &zipzi_core::state::DocumentState,
        selection: &[ObjectRef],
    ) -> anyhow::Result<Self> {
        self.with_pre_glue_points(
            model,
            selection
                .iter()
                .filter(|o| o.kind == K::Mesh)
                .map(|o| o.id.as_str()),
        )
    }

    /// Mesh Edit projects both artwork and handles before Glue. Runtime/export
    /// and other viewports retain the evaluated frame and its relationship data.
    pub(crate) fn without_glue(&self, document: &Document) -> anyhow::Result<Self> {
        if self.glue_operations.is_empty() {
            return Ok(self.clone());
        }
        let affected: HashSet<_> = self
            .glue_operations
            .iter()
            .flat_map(|op| [op.mesh_a.as_str(), op.mesh_b.as_str()])
            .collect();
        let mut scene = self.with_pre_glue_points(&document.model(), affected.iter().copied())?;
        {
            let frame = Arc::make_mut(&mut scene.source.viewport_frame);
            for drawable in &mut frame.drawables {
                if !affected.contains(drawable.id.as_str()) {
                    continue;
                }
                if let Some(mesh) = scene
                    .mesh_slots
                    .get(&drawable.id)
                    .map(|&slot| &scene.meshes[slot])
                {
                    drawable.positions = mesh
                        .vertices
                        .iter()
                        .map(|(_, p)| zipzi_core::Vec2::new(p.x, p.y))
                        .collect();
                }
            }
        }
        scene.glue_operations = Arc::from([]);
        scene.glue_map = Arc::new(crate::mesh_edit::GlueMap::default());
        Ok(scene)
    }

    fn with_pre_glue_points<'a>(
        &self,
        doc: &zipzi_core::state::DocumentState,
        meshes_to_restore: impl Iterator<Item = &'a str>,
    ) -> anyhow::Result<Self> {
        let mut scene = self.clone();
        let values = self.parameter_values();
        let skeletal = doc.rig().and_then(|rig| {
            let prepared = doc.prepared_rig().ok().flatten()?;
            let worlds = rig
                .bones
                .iter()
                .map(|b| {
                    self.skeleton
                        .skin_worlds
                        .get(&b.id)
                        .or_else(|| self.skeleton.worlds.get(&b.id))
                        .copied()
                })
                .collect::<Option<Vec<_>>>()?;
            let slots: HashMap<_, _> = doc
                .mesh_order()
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            Some((prepared, worlds, slots))
        });
        let mut meshes = self.meshes.to_vec();
        for id in meshes_to_restore {
            let Some(&slot) = self.mesh_slots.get(id) else {
                continue;
            };
            let mesh = doc.mesh(id).unwrap();
            let space = crate::control_edit::ControlSpace::for_model(doc, self, mesh.parent())?;
            let mut local = zipzi_core::evaluation::authoring_mesh_positions(doc, id, values)
                .map_err(|e| anyhow::anyhow!("{}", e.message))?;
            if let Some((rig, worlds, slots)) = &skeletal {
                rig.evaluate_mesh_geometry(slots[id], mesh, worlds, &mut local, None)?;
            }
            let m = Arc::make_mut(&mut meshes[slot]);
            m.vertices = mesh
                .vertex_ids
                .iter()
                .copied()
                .zip(local.into_iter().map(|p| space.to_model(p)))
                .collect();
            m.bounds = bounds(m.vertices.iter().map(|(_, p)| *p));
        }
        scene.meshes = meshes.into();
        for g in scene.topology.glues.iter() {
            if let Some(control) = scene.controls.iter_mut().find(|c| c.object == g.object) {
                let (Some(&a_slot), Some(&b_slot)) = (
                    scene.mesh_slots.get(&g.mesh_a),
                    scene.mesh_slots.get(&g.mesh_b),
                ) else {
                    continue;
                };
                control.points.clear();
                for &(a, b) in &g.pairs {
                    control.points.extend([
                        scene.meshes[a_slot].vertices[a].1,
                        scene.meshes[b_slot].vertices[b].1,
                    ]);
                }
            }
        }
        Ok(scene)
    }

    pub(crate) fn with_manual_uv(
        &self,
        document: &Document,
        target: &crate::ManualMeshTarget,
        source: SceneSnapshot,
    ) -> Self {
        let mut scene = self.clone();
        let model = document.model();
        if let Some(&slot) = self.mesh_slots.get(&target.object.id) {
            if let Some(mesh) = model.mesh(&target.object.id) {
                let mut meshes = self.meshes.to_vec();
                let m = Arc::make_mut(&mut meshes[slot]);
                m.vertices = mesh
                    .vertex_ids
                    .iter()
                    .copied()
                    .zip(mesh.uvs.iter().map(|&uv| {
                        let p = target.mapping.position(uv);
                        ModelPoint { x: p.x, y: p.y }
                    }))
                    .collect();
                m.bounds = bounds(m.vertices.iter().map(|(_, p)| *p));
                scene.meshes = meshes.into();
            }
        }
        scene.controls.clear();
        scene.control_slots = Arc::new(HashMap::new());
        scene.beziers.clear();
        scene.visible_meshes = HashSet::from([target.object.id.clone()]);
        scene.mesh_picking = Arc::new(MeshPickingLookup::new(&source.viewport_frame));
        scene.source = source;
        scene
    }

    pub fn new(document: &Document, source: SceneSnapshot) -> Self {
        Self::build(document, &document.view(), source, None)
    }
    /// Controls and authoring handles are captured anew even when meshes are reused.
    #[cfg(test)]
    pub(crate) fn with_positions(&self, document: &Document, source: SceneSnapshot) -> Self {
        Self::build(document, &document.view(), source, Some(self))
    }
    pub(crate) fn build(
        document: &Document,
        view: &crate::DocumentView,
        source: SceneSnapshot,
        previous: Option<&Self>,
    ) -> Self {
        Self::build_from(
            view.model(),
            document.canvas_topology_for(view),
            &view.object_state_index(),
            source,
            previous,
            None,
        )
    }

    pub(crate) fn from_evaluated_animation(
        model: &zipzi_core::state::DocumentState,
        object_states: &crate::ObjectStateIndex,
        source: SceneSnapshot,
        skeleton: Arc<CanvasSkeleton>,
        previous: Option<&Self>,
    ) -> Self {
        let topology = previous.map_or_else(
            || Arc::new(crate::canvas_topology::CanvasTopology::new(model)),
            |scene| scene.topology.clone(),
        );
        Self::build_from(
            model,
            topology,
            object_states,
            source,
            previous,
            Some(skeleton),
        )
    }

    fn build_from(
        model: &zipzi_core::state::DocumentState,
        topology: Arc<crate::canvas_topology::CanvasTopology>,
        object_state: &crate::ObjectStateIndex,
        source: SceneSnapshot,
        previous: Option<&Self>,
        skeleton: Option<Arc<CanvasSkeleton>>,
    ) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.canvas_geometry_build");
        let index = topology.index.clone();
        let previous = previous.filter(|previous| previous.topology.same_geometry(&topology));
        let mesh_picking = mesh_picking(&source, previous);
        let visible_meshes = visible_meshes(&source.viewport_frame, &mesh_picking);
        let to_model = |p: zipzi_core::Vec2| ModelPoint { x: p.x, y: p.y };
        let meshes: Arc<[Arc<MeshGeometry>]> = source
            .viewport_frame
            .drawables
            .iter()
            .enumerate()
            .filter_map(|(slot, d)| {
                let m = topology.meshes.get(&d.id)?;
                if let Some(previous) = previous
                    && previous
                        .source
                        .viewport_frame
                        .drawables
                        .get(slot)
                        .is_some_and(|old| old.id == d.id && old.positions == d.positions)
                    && let Some(&mesh_slot) = previous.mesh_slots.get(&d.id)
                {
                    return Some(previous.meshes[mesh_slot].clone());
                }
                let vertices: Vec<_> = m
                    .vertex_ids
                    .iter()
                    .copied()
                    .zip(d.positions.iter().copied().map(to_model))
                    .collect();
                Some(Arc::new(MeshGeometry {
                    id: d.id.clone(),
                    bounds: bounds(vertices.iter().map(|(_, p)| *p)),
                    vertices,
                    triangles: m.triangles.clone(),
                    edges: m.edges.clone(),
                    boundary_edges: m.boundary.clone(),
                }))
            })
            .collect();
        let mut controls = Vec::new();
        for evaluated in &source.viewport_frame.deformers {
            let Some(t) = topology.controls.get(&evaluated.id) else {
                continue;
            };
            let object = ObjectRef::new(K::Deformer, &evaluated.id);
            let visible = object_state.state(&object).visible();
            controls.push(ControlGeometry {
                object,
                kind: t.kind,
                points: evaluated.points.iter().copied().map(to_model).collect(),
                rotation_axis: evaluated.rotation_axis.map(|axis| {
                    // Rotate the scale-independent axis before any translation.
                    // Imported Cubism handles use a vertical zero-angle reference.
                    let angle = model
                        .editor_state()
                        .rotation_bone_angle_offsets
                        .get(&evaluated.id)
                        .copied()
                        .unwrap_or(0.)
                        .to_radians();
                    let (sin, cos) = angle.sin_cos();
                    crate::ModelVector {
                        x: cos * axis.x - sin * axis.y,
                        y: sin * axis.x + cos * axis.y,
                    }
                }),
                rotation_bone_length: model
                    .editor_state()
                    .rotation_bone_lengths
                    .get(&evaluated.id)
                    .copied()
                    .unwrap_or(crate::deformer::ROTATION_BONE_LENGTH),
                rotation_bone_reference_scale: model
                    .rotation_bone_reference_scale(&evaluated.id)
                    .unwrap_or(1.),
                edges: t.edges.clone(),
                enabled: evaluated.enabled,
                visible,
            });
        }
        let mesh_slots = previous
            .filter(|previous| {
                previous.meshes.len() == meshes.len()
                    && previous
                        .meshes
                        .iter()
                        .zip(meshes.iter())
                        .all(|(a, b)| a.id == b.id)
            })
            .map(|previous| previous.mesh_slots.clone())
            .unwrap_or_else(|| {
                Arc::new(
                    meshes
                        .iter()
                        .enumerate()
                        .map(|(i, m)| (m.id.clone(), i))
                        .collect(),
                )
            });
        for g in topology.glues.iter() {
            let (Some(&a), Some(&b)) = (mesh_slots.get(&g.mesh_a), mesh_slots.get(&g.mesh_b))
            else {
                continue;
            };
            let mut points = Vec::new();
            let mut edges = Vec::new();
            for &(a_slot, b_slot) in &g.pairs {
                if let (Some((_, a)), Some((_, b))) = (
                    meshes[a].vertices.get(a_slot),
                    meshes[b].vertices.get(b_slot),
                ) {
                    let i = points.len();
                    points.extend([*a, *b]);
                    edges.push((i, i + 1));
                }
            }
            controls.push(ControlGeometry {
                object: g.object.clone(),
                kind: ControlKind::Glue,
                rotation_axis: None,
                rotation_bone_length: crate::deformer::ROTATION_BONE_LENGTH,
                rotation_bone_reference_scale: 1.,
                points,
                edges: edges.into(),
                enabled: visible_meshes.contains(&g.mesh_a) && visible_meshes.contains(&g.mesh_b),
                visible: object_state.state(&g.object).visible(),
            });
        }
        let texture_slots = source
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| (t.asset_id.clone(), i))
            .collect();
        let control_slots = previous
            .filter(|previous| {
                previous.controls.len() == controls.len()
                    && previous
                        .controls
                        .iter()
                        .zip(&controls)
                        .all(|(a, b)| a.object == b.object)
            })
            .map(|previous| previous.control_slots.clone())
            .unwrap_or_else(|| {
                Arc::new(
                    controls
                        .iter()
                        .enumerate()
                        .map(|(i, c)| (c.object.id.clone(), i))
                        .collect(),
                )
            });
        let parameter_values = Self::capture_parameter_values(&source, previous);
        let glue_operations = zipzi_core::evaluation::evaluated_glue_operations(
            model,
            &parameter_values,
            Some(&source.viewport_frame.slot_members),
        )
        .unwrap_or_default();
        let skeleton = skeleton.unwrap_or_else(|| {
            if let Some(pose) = &source.modeling_rig_pose {
                Arc::new(CanvasSkeleton::from_evaluated(model, pose))
            } else {
                Arc::new(CanvasSkeleton::capture(model, &source.viewport_frame))
            }
        });
        // The inverse depends on ordered Glue weights and pairs, not posed positions.
        let (glue_operations, glue_map) = if let Some(previous) = previous.filter(|old| {
            old.glue_operations.len() == glue_operations.len()
                && old
                    .glue_operations
                    .iter()
                    .zip(&glue_operations)
                    .all(|(a, b)| {
                        let GlueOperation {
                            mesh_a,
                            vertex_a,
                            mesh_b,
                            vertex_b,
                            amount_a,
                            amount_b,
                        } = a;
                        *mesh_a == b.mesh_a
                            && *vertex_a == b.vertex_a
                            && *mesh_b == b.mesh_b
                            && *vertex_b == b.vertex_b
                            && *amount_a == b.amount_a
                            && *amount_b == b.amount_b
                    })
        }) {
            (previous.glue_operations.clone(), previous.glue_map.clone())
        } else {
            let map = Arc::new(crate::mesh_edit::GlueMap::new(&glue_operations));
            (glue_operations.into(), map)
        };
        let mut scene = Self {
            skeleton,
            parameter_values,
            beziers: HashMap::new(),
            meshes,
            controls,
            index,
            source,
            mesh_slots,
            mesh_picking,
            control_slots,
            texture_slots,
            visible_meshes,
            isolation_scope: None,
            topology,
            glue_operations,
            glue_map,
        };
        for c in &scene.controls {
            if c.kind == ControlKind::Warp {
                if let Some(authoring) =
                    crate::warp_bezier::authored(model, &c.object, &scene.parameter_values)
                {
                    scene
                        .beziers
                        .insert(c.object.id.clone(), Arc::new(authoring));
                }
            }
        }
        scene
    }
    /// Reuse immutable positions while publishing the new opacity, masks and
    /// render plan for picking. Older presented frames retain their own source.
    pub(crate) fn with_appearance(
        &self,
        document: &Document,
        view: &crate::DocumentView,
        source: SceneSnapshot,
    ) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.canvas_geometry_appearance");
        let topology = document.canvas_topology_for(view);
        let object_state = view.object_state_index();
        if !self.topology.same_geometry(&topology) {
            return Self::build_from(view.model(), topology, &object_state, source, None, None);
        }
        let mesh_picking = mesh_picking(&source, Some(self));
        let visible_meshes = visible_meshes(&source.viewport_frame, &mesh_picking);
        let mut controls = self.controls.clone();
        for control in &mut controls {
            if control.object.kind == K::Deformer {
                control.visible = object_state.state(&control.object).visible();
            }
            if control.kind == ControlKind::Glue {
                control.visible = object_state.state(&control.object).visible();
                if let Some(g) = topology.glues.iter().find(|g| g.object == control.object) {
                    control.enabled =
                        visible_meshes.contains(&g.mesh_a) && visible_meshes.contains(&g.mesh_b);
                }
            }
        }
        let texture_slots = source
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| (t.asset_id.clone(), i))
            .collect();
        let parameter_values = Self::capture_parameter_values(&source, Some(self));
        Self {
            parameter_values,
            beziers: self.beziers.clone(),
            skeleton: self.skeleton.clone(),
            glue_operations: self.glue_operations.clone(),
            glue_map: self.glue_map.clone(),
            meshes: self.meshes.clone(),
            controls,
            index: topology.index.clone(),
            source,
            mesh_slots: self.mesh_slots.clone(),
            mesh_picking,
            control_slots: self.control_slots.clone(),
            texture_slots,
            visible_meshes,
            isolation_scope: None,
            topology,
        }
    }
}

fn mesh_picking(source: &SceneSnapshot, previous: Option<&CanvasScene>) -> Arc<MeshPickingLookup> {
    previous
        .filter(|p| Arc::ptr_eq(&p.source.viewport_frame, &source.viewport_frame))
        .map_or_else(
            || Arc::new(MeshPickingLookup::new(&source.viewport_frame)),
            |p| p.mesh_picking.clone(),
        )
}

/// Structural visibility for component overlays and rectangle selection. Texture
/// holes and masks still allow editing the selected mesh's complete topology.
fn visible_meshes(
    frame: &zipzi_core::DrawableFrame,
    lookup: &MeshPickingLookup,
) -> HashSet<String> {
    let eligible = |d: &zipzi_core::Drawable, opacity: f32| {
        d.enabled && d.visible && d.opacity.clamp(0., 1.) * opacity > PICK_ALPHA
    };
    if frame.render_plan.is_empty() {
        return frame
            .drawables
            .iter()
            .filter(|d| eligible(d, 1.))
            .map(|d| d.id.clone())
            .collect();
    }
    let mut opacity = vec![1.];
    let mut result = HashSet::new();
    for command in &frame.render_plan {
        match command {
            RenderCommand::BeginOffscreen { offscreen_id } => {
                let group = lookup
                    .offscreens
                    .get(offscreen_id)
                    .map(|&i| &frame.offscreens[i])
                    .filter(|o| o.enabled)
                    .map_or(0., |o| o.opacity.clamp(0., 1.));
                opacity.push(opacity.last().unwrap() * group);
            }
            RenderCommand::DrawMesh { mesh_id } => {
                if lookup
                    .drawables
                    .get(mesh_id)
                    .is_some_and(|&i| eligible(&frame.drawables[i], *opacity.last().unwrap()))
                {
                    result.insert(mesh_id.clone());
                }
            }
            RenderCommand::EndOffscreen { .. } => {
                if opacity.len() > 1 {
                    opacity.pop();
                }
            }
        }
    }
    result
}
