//! A canvas vertex edits the same motion target as the Mesh Deform inspector.
//! All displacements are relative to the captured pose, never to the last draft.
use super::*;
use crate::control_edit::ControlSpace;
use crate::tools::region::SelectionOperation;
use std::{collections::HashMap, sync::Arc};
use zipzi_core::{
    Vec2,
    skeleton::{BoneWorld, MeshSkinning},
};

pub(super) struct MeshDrag {
    pub(super) hit: ComponentRef,
    pub(super) vertices: Vec<ComponentRef>,
    pub(super) toggle: bool,
    keys: HashMap<ObjectRef, Option<TimelineKeyRef>>,
    scale: f32,
    scene: Arc<CanvasScene>,
    mapping: Vec<Mapping>,
}

struct ParentPoint {
    input: Vec2,
    space: Arc<ControlSpace>,
}

impl ParentPoint {
    fn displaced(&self, delta: ModelVector) -> Result<Vec2> {
        let origin = self.space.to_model(self.input);
        self.space.from_model(
            ModelPoint {
                x: origin.x + delta.x,
                y: origin.y + delta.y,
            },
            self.input,
        )
    }
}

enum Mapping {
    Local(ParentPoint),
    Weighted {
        start: Vec2,
        world: BoneWorld,
        weight: f32,
        influence: u32,
        post_skin: Option<(ParentPoint, Arc<MeshSkinning>)>,
    },
}

impl Editor {
    pub(in crate::viewport) fn begin_animation_vertex(
        &mut self,
        frame: &CanvasFrame,
        point: ViewportPoint,
        hit: &ComponentRef,
        shift: bool,
        alt: bool,
    ) -> Result<ViewportInputUpdate> {
        let binding = frame.version.binding;
        let op = SelectionOperation::from_modifiers(shift, alt);
        let mut vertices = self.canvas_components().to_vec();
        let toggle = op.press_point(&mut vertices, hit);
        if op == SelectionOperation::Remove {
            self.set_animation_vertices(vertices);
            return Ok(Default::default());
        }
        // Retain the group while placing the grabbed point in the inspector.
        if vertices.last() != Some(hit) {
            vertices.retain(|c| c != hit);
            vertices.push(hit.clone());
        }
        let animation = self.animation().unwrap();
        let mode = animation.preview_mode;
        let shown_time = animation.edit_time;
        let motion = animation.motion.as_ref().map(|m| m.clip_id.clone());
        let mut keys = HashMap::new();
        let mut write_time = None;
        let mut writable = motion.is_some();
        for c in &vertices {
            if !keys.contains_key(&c.object) {
                let Ok(([key, _], time)) = self.mesh_write_target(&c.object, shown_time) else {
                    writable = false;
                    break;
                };
                if write_time.is_some_and(|t| t != time)
                    || !frame.geometry.mesh_visible(&c.object.id)
                {
                    writable = false;
                    break;
                }
                write_time = Some(time);
                keys.insert(c.object.clone(), key);
            }
        }
        // Read-only poses allow selection, but never partially write a group.
        if !writable {
            if toggle {
                vertices.pop();
            }
            self.set_animation_vertices(vertices);
            return Ok(Default::default());
        }
        self.current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let time = write_time.unwrap();
        self.set_animation_vertices(vertices.clone());
        self.start_pose_drag(
            binding,
            hit.object.clone(),
            point,
            PoseControl::Mesh(Box::new(MeshDrag {
                hit: hit.clone(),
                vertices,
                keys,
                toggle,
                scale: frame.transform.scale,
                scene: frame.geometry.clone(),
                mapping: Vec::new(),
            })),
            PoseTarget::Animation {
                previous_selection: None,
                motion: motion.unwrap(),
                time,
                deferred: (mode == AnimationPreviewMode::Result || time != shown_time).then_some(
                    DeferredPose {
                        mode,
                        local_time: shown_time,
                        transform: frame.transform,
                        joint: None,
                    },
                ),
                keys: [None, None],
                draft: None,
            },
        )
    }
}

impl MeshDrag {
    /// Replace the result frame with the snapped clip pose once, before previewing.
    pub(super) fn resample(
        &mut self,
        editor: &Editor,
        frame: zipzi_core::DrawableFrame,
        skeleton: crate::picking::CanvasSkeleton,
    ) {
        let doc = editor.document().unwrap();
        let states = doc.object_state_index();
        let frame = Arc::new(frame);
        let source = SceneSnapshot {
            viewport_frame: states.viewport_frame(&frame),
            runtime_frame: frame,
            ..self.scene.source.clone()
        };
        self.scene = Arc::new(CanvasScene::from_evaluated_animation(
            &doc.model(),
            &states,
            source,
            Arc::new(skeleton),
            Some(&self.scene),
        ));
    }

    fn capture(&mut self, editor: &Editor, time: f32) -> Result<()> {
        let document = editor.document().unwrap();
        let model = document.model();
        let mut spaces: HashMap<&str, Arc<ControlSpace>> = HashMap::new();
        // A key may address multiple influences on one vertex. Match the
        // inspector's first one without rescanning the key for every point.
        let mut keyed = HashMap::new();
        for (object, key) in &self.keys {
            if let Some(offsets) = key
                .as_ref()
                .and_then(|key| key.mesh_deform_key(&model, &object.id))
                .and_then(|sample| sample.influence_offsets.as_ref())
            {
                for point in offsets.iter() {
                    keyed
                        .entry((object.id.as_str(), point.vertex_id))
                        .or_insert(point.influence_id);
                }
            }
        }
        let mut poses = HashMap::new();
        let mut skin_vertices = HashMap::new();
        let mut inputs = HashMap::new();
        let mut channels = None;
        let projection = editor
            .timeline_baseline_projection()
            .ok_or_else(|| anyhow!("Select a motion"))?;
        let clip = model
            .motion(&projection.clip_id)
            .ok_or_else(|| anyhow!("Motion no longer exists"))?;
        for object in self.keys.keys() {
            let id = object.id.as_str();
            let mesh = model
                .mesh(id)
                .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
            if (mesh.skinning.is_none() || mesh.parent_id.is_some())
                && let std::collections::hash_map::Entry::Vacant(entry) =
                    spaces.entry(mesh.parent())
            {
                entry.insert(Arc::new(ControlSpace::new(
                    document,
                    &self.scene,
                    mesh.parent(),
                )?));
            }
            if mesh.skinning.is_some() && mesh.parent_id.is_some() {
                // The inverse must start on the same branch of the posed Warp,
                // including offsets on influences other than the one being edited.
                if channels.is_none() {
                    channels = Some(zipzi_animation::skeletal::sample_mesh_deform_channels(
                        &model, clip, time,
                    )?);
                }
                let points =
                    crate::mesh_edit::parent_input(&model, mesh, &self.scene, channels.as_ref())?;
                inputs.insert(
                    id,
                    mesh.vertex_ids
                        .iter()
                        .copied()
                        .zip(points)
                        .collect::<HashMap<_, _>>(),
                );
            }
            if self.vertices.len() > 1 {
                poses.insert(
                    id,
                    zipzi_animation::MeshDeformPose::sample(&model, clip, id, time)?,
                );
                if let Some(skin) = &mesh.skinning {
                    skin_vertices.insert(id, skin.vertices_by_id());
                }
            }
        }
        let mut mappings = Vec::with_capacity(self.vertices.len());
        for c in &self.vertices {
            let mesh_id = &c.object.id;
            ensure!(
                self.scene.mesh_visible(mesh_id),
                "Mesh is hidden at the write frame"
            );
            let mesh = model
                .mesh(mesh_id)
                .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
            let position = |influence| {
                if let Some(pose) = poses.get(mesh_id.as_str()) {
                    let sample = pose
                        .get(c.id, influence)
                        .ok_or_else(|| anyhow!("Missing mesh deform target"))?;
                    Ok(Vec2::new(
                        sample.base.x + sample.offset.x,
                        sample.base.y + sample.offset.y,
                    ))
                } else {
                    editor.mesh_deform_position(mesh_id, c.id, influence, time)
                }
            };
            let mapping = if let Some(skin) = &mesh.skinning {
                let vertex = skin_vertices
                    .get(mesh_id.as_str())
                    .map_or_else(
                        || skin.vertex(c.id),
                        |vertices| vertices.get(&c.id).copied(),
                    )
                    .ok_or_else(|| anyhow!("Vertex no longer exists"))?;
                let influence = keyed.get(&(mesh_id.as_str(), c.id)).copied();
                let i = editor
                    .timeline_view()
                    .unwrap()
                    .mesh_deform_influence(mesh_id, vertex, influence)
                    .ok_or_else(|| anyhow!("Vertex has no bone influence"))?;
                let bind = &i.bind;
                ensure!(bind.weight > 0., "Choose a nonzero bone influence");
                let skeleton = &self.scene.skeleton;
                let world = *skeleton
                    .skin_worlds
                    .get(&bind.bone_id)
                    .or_else(|| skeleton.worlds.get(&bind.bone_id))
                    .ok_or_else(|| anyhow!("Bone is unavailable at the write frame"))?;
                Mapping::Weighted {
                    start: position(Some(i.id))?,
                    influence: i.id,
                    world,
                    weight: bind.weight,
                    post_skin: inputs.get(mesh_id.as_str()).map(|points| {
                        (
                            ParentPoint {
                                input: points[&c.id],
                                space: spaces[mesh.parent()].clone(),
                            },
                            skin.clone(),
                        )
                    }),
                }
            } else {
                Mapping::Local(ParentPoint {
                    input: position(None)?,
                    space: spaces[mesh.parent()].clone(),
                })
            };
            mappings.push(mapping);
        }
        self.mapping = mappings;
        Ok(())
    }

    pub(super) fn command(
        &mut self,
        editor: &Editor,
        time: f32,
        press: ViewportPoint,
        point: ViewportPoint,
    ) -> Result<Option<TimelineCommand>> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        if !BoneDrag::exceeds_threshold(press, point) {
            return Ok(None);
        }
        self.toggle = false;
        if self.mapping.is_empty() {
            self.capture(editor, time)?;
        }
        let desired = ModelVector {
            x: (point.x - press.x) / self.scale,
            y: (press.y - point.y) / self.scale,
        };
        let requested: Vec<_> = self
            .vertices
            .iter()
            .map(|c| ((c.object.id.clone(), c.id), desired))
            .collect();
        let deltas = self.scene.glue_map.solve(&requested)?;
        let mut writes = Vec::with_capacity(self.vertices.len());
        for ((c, mapping), delta) in self.vertices.iter().zip(&self.mapping).zip(deltas) {
            let (next, influence) = match mapping {
                Mapping::Local(parent) => (parent.displaced(delta)?, None),
                Mapping::Weighted {
                    start,
                    world,
                    weight,
                    influence,
                    post_skin,
                } => {
                    // Undo the live parent first, then restore the frozen bind
                    // frame before mapping the displacement into this bone.
                    let displacement = if let Some((parent, skin)) = post_skin {
                        let p = parent.displaced(delta)?;
                        skin.model_delta([
                            f64::from(p.x) - f64::from(parent.input.x),
                            f64::from(p.y) - f64::from(parent.input.y),
                        ])
                    } else {
                        [delta.x.into(), delta.y.into()]
                    };
                    let [x, y] = world
                        .inverse_vector(displacement)
                        .ok_or_else(|| anyhow!("The bone transform is singular"))?;
                    (
                        Vec2::new(start.x + x as f32 / weight, start.y + y as f32 / weight),
                        Some(*influence),
                    )
                }
            };
            ensure!(
                next.x.is_finite() && next.y.is_finite(),
                "Invalid mesh displacement"
            );
            writes.push(editor.mesh_deform_field_command(
                &c.object.id,
                c.id,
                influence,
                self.keys[&c.object].as_ref(),
                Some(next.x),
                Some(next.y),
            )?);
        }
        Ok(Some(TimelineCommand::WriteSelection(writes)))
    }
}
