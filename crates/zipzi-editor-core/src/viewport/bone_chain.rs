//! Create Bones keeps attachment picks separate from the selected parent. A stroke
//! owns only viewport feedback until release publishes the complete document edit.
use crate::tools::region::{SelectionOperation, SelectionRegion};
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_sdk::Version;

pub(crate) struct BoneChain {
    pub(crate) viewport: ViewportId,
    pub(crate) document: DocumentId,
    pick_modifier: bool,
    version: Version,
    meshes: Vec<ObjectRef>,
    stroke: Option<BoneStroke>,
}

impl BoneChain {
    pub(crate) fn add_parent_links(
        &self,
        frame: &CanvasFrame,
        endpoints: &std::collections::HashMap<&str, (ViewportPoint, ViewportPoint)>,
        overlay: &mut OverlaySnapshot,
    ) {
        let mut link = |origin, parent: &str| {
            if let Some(&(_, tip)) = endpoints.get(parent)
                // Below one dash period the joints already read as connected.
                && crate::picking::distance2(origin, tip) >= 6_f32.powi(2)
            {
                overlay.bone_parent_links.push((origin, tip));
            }
        };
        for bone in &frame.geometry.skeleton.bones {
            if let Some(parent) = bone.parent_id.as_deref()
                && let Some(&(origin, _)) = endpoints.get(bone.object.id.as_str())
            {
                link(origin, parent);
            }
        }
        if let Some(stroke) = self
            .stroke
            .as_ref()
            .filter(|s| !s.pick_meshes && s.parent_hit.is_none())
            && let Some(parent) = stroke
                .selection
                .as_ref()
                .filter(|o| o.kind == ObjectKind::Bone)
        {
            link(stroke.start, &parent.id);
        }
    }
}

struct BoneStroke {
    start: ViewportPoint,
    current: ViewportPoint,
    frame: FrameVersion,
    selection: Option<ObjectRef>,
    // A press on a bone selects it on click and becomes a drawing stroke on drag.
    parent_hit: Option<ObjectRef>,
    pick_meshes: bool,
    siblings: bool,
    selection_operation: SelectionOperation,
    dragged: bool,
}

impl BoneStroke {
    fn move_to(&mut self, point: ViewportPoint) {
        self.current = point;
        let threshold = if self.pick_meshes {
            crate::tools::SELECTION_DRAG_DISTANCE
        } else {
            2.
        };
        self.dragged |= crate::picking::distance2(self.start, point) >= threshold.powi(2);
        if self.dragged {
            self.parent_hit = None;
        }
    }
}

impl Editor {
    pub fn bone_chain_active_for(&self, binding: ViewportBinding) -> bool {
        self.bone_chain.as_ref().is_some_and(|chain| {
            chain.viewport == binding.viewport
                && chain.document == binding.document
                && self.viewport_binding_valid(binding)
                && self.active_tool() == ToolId::Select
                && !self.manual_active()
                && self
                    .document()
                    .is_some_and(|doc| doc.session.version() == chain.version)
        })
    }

    pub fn can_draw_bone_chain(&self, binding: ViewportBinding) -> bool {
        self.viewport_binding_valid(binding)
            && binding.kind == ViewportKind::Modeling
            && self.edit_target() == crate::EditTarget::Setup
            && self.editing_context() == Some(EditingContext::Modeling)
            && !self.manual_active()
            && !self.is_busy()
            && self.document().is_some()
    }

    pub fn set_bone_chain_tool(&mut self, binding: ViewportBinding, enabled: bool) -> Result<()> {
        if !enabled {
            self.cancel_bone_chain_for(binding);
            return Ok(());
        }
        self.sync_runtime()?;
        ensure!(
            self.can_draw_bone_chain(binding),
            "Open a Modeling viewport to create bones"
        );
        self.cancel_gesture();
        self.cancel_pose_interaction();
        ensure!(
            !self.document().unwrap().has_pending_edit(),
            "Finish the current edit before drawing bones"
        );
        if self.active_tool() != ToolId::Select {
            self.execute_for(binding.document, EditorCommand::SetTool(ToolId::Select))?;
        }
        self.active_session_mut()
            .unwrap()
            .modeling
            .tools
            .clear_hover();
        self.bone_chain = Some(BoneChain {
            viewport: binding.viewport,
            document: binding.document,
            pick_modifier: false,
            version: self.document().unwrap().session.version(),
            meshes: Vec::new(),
            stroke: None,
        });
        Ok(())
    }

    pub(crate) fn cancel_bone_chain_for(&mut self, binding: ViewportBinding) {
        if self.bone_chain.as_ref().is_some_and(|chain| {
            chain.viewport == binding.viewport && chain.document == binding.document
        }) {
            if let Some(token) = self
                .current_viewport_interaction()
                .filter(|t| t.binding == binding && t.kind == ViewportInteractionKind::CreateBone)
            {
                self.cancel_viewport_interaction(token);
            }
            self.active_session_mut()
                .unwrap()
                .modeling
                .tools
                .clear_hover();
            self.bone_chain = None;
        }
    }

    pub(crate) fn cancel_bone_stroke(&mut self) {
        if let Some(chain) = &mut self.bone_chain {
            chain.stroke = None;
        }
    }

    pub(crate) fn execute_bone_chain_history(&mut self, command: EditorCommand) -> Result<()> {
        if let Some(token) = self.current_viewport_interaction()
            && token.kind == ViewportInteractionKind::CreateBone
        {
            self.cancel_viewport_interaction(token);
        }
        let session = self.active_session_mut().unwrap();
        let doc = &session.document;
        // Undo can remove the selected child. Keep its surviving parent as the
        // starting context for the next stroke, including the Part of a root.
        let parent = doc
            .context()
            .selection
            .as_ref()
            .filter(|o| matches!(command, EditorCommand::Undo) && o.kind == ObjectKind::Bone)
            .and_then(|o| {
                let model = doc.model();
                let record = model.bone_record(&o.id)?;
                Some(match &record.bone.parent_id {
                    Some(id) => ObjectRef::new(ObjectKind::Bone, id),
                    None => ObjectRef::new(ObjectKind::Part, record.part_id.as_str()),
                })
            });
        session.execute(command)?;
        let doc = &mut session.document;
        let states = doc.object_state_index();
        if doc.context().selection.is_none()
            && let Some(parent) = parent.filter(|o| states.contains(o))
        {
            doc.select_object(parent)?;
        }
        let version = doc.session.version();
        let chain = self.bone_chain.as_mut().unwrap();
        chain.version = version;
        chain
            .meshes
            .retain(|o| states.contains(o) && states.state(o).visible() && !states.is_locked(o));
        Ok(())
    }

    fn bone_chain_parent_at(&self, frame: &CanvasFrame, point: ViewportPoint) -> Option<ObjectRef> {
        let session = self.active_session()?;
        frame
            .geometry
            .bone_hits(
                point,
                frame.transform,
                &session.document.object_state_index(),
                &session.document.context().selections,
                session.modeling.tools.deformer_visibility_for(frame),
            )
            .next()
            .map(|(bone, ..)| bone.object.clone())
    }

    pub(crate) fn hover_bone_chain(
        &mut self,
        binding: ViewportBinding,
        point: Option<ViewportPoint>,
    ) {
        let chain = self.bone_chain.as_ref().unwrap();
        let hit = point.and_then(|p| {
            let frame = self.displayed_modeling_frame(binding)?;
            if chain.pick_modifier {
                frame.geometry.selectable_mesh_at(
                    frame.transform.to_model(p),
                    &chain.meshes,
                    &self.document()?.object_state_index(),
                )
            } else {
                self.bone_chain_parent_at(frame, p)
            }
        });
        self.active_session_mut()
            .unwrap()
            .modeling
            .tools
            .set_object_hover(binding, point, hit);
    }

    pub fn sync_bone_pick_modifier(&mut self, primary: bool) {
        if let Some(chain) = &mut self.bone_chain
            && std::mem::replace(&mut chain.pick_modifier, primary) != primary
            && chain.stroke.is_none()
            && let Some((binding, point)) =
                self.active_session().and_then(|s| s.modeling.tools.pointer)
            && self.bone_chain_active_for(binding)
        {
            self.hover_bone_chain(binding, Some(point));
        }
    }

    pub(crate) fn begin_bone_stroke(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
        siblings: bool,
        pick_meshes: bool,
        alt: bool,
    ) -> Result<ViewportInputUpdate> {
        let token =
            self.acquire_viewport_interaction(binding, ViewportInteractionKind::CreateBone)?;
        let frame = self.displayed_modeling_frame(binding).unwrap();
        let parent_hit = if pick_meshes {
            None
        } else {
            self.bone_chain_parent_at(frame, point)
        };
        let frame = frame.version;
        let selection = self.document().unwrap().context().selection.clone();
        self.active_session_mut()
            .unwrap()
            .modeling
            .tools
            .set_object_hover(
                binding,
                parent_hit.as_ref().map(|_| point),
                parent_hit.clone(),
            );
        let chain = self.bone_chain.as_mut().unwrap();
        chain.pick_modifier = pick_meshes;
        chain.stroke = Some(BoneStroke {
            start: point,
            current: point,
            frame,
            selection,
            parent_hit,
            siblings,
            selection_operation: SelectionOperation::from_modifiers(siblings, alt),
            pick_meshes,
            dragged: false,
        });
        Ok(ViewportInputUpdate {
            capture: Some(token),
            model_changed: false,
        })
    }

    pub(crate) fn update_bone_stroke(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
        modifiers: Option<(bool, bool)>,
    ) -> Result<ViewportInputUpdate> {
        ensure!(
            self.viewport_interaction_valid(token),
            "Bone creation context changed"
        );
        let chain = self.bone_chain.as_mut().unwrap();
        let stroke = chain
            .stroke
            .as_mut()
            .ok_or_else(|| anyhow!("No active bone stroke"))?;
        if let Some((shift, alt)) = modifiers {
            stroke.selection_operation = SelectionOperation::from_modifiers(shift, alt);
        }
        match input {
            CanvasInput::Up { point } => {
                let mut stroke = chain.stroke.take().unwrap();
                self.viewport_interaction = None;
                self.sync_runtime()?;
                ensure!(
                    self.bone_chain_active_for(token.binding),
                    "Bone creation context changed"
                );
                self.validate_modeling_press(token.binding)?;
                let frame = self.displayed_modeling_frame(token.binding).unwrap();
                ensure!(
                    frame.version.scene == stroke.frame.scene
                        && frame.version.viewport == stroke.frame.viewport
                        && self.document().unwrap().context().selection == stroke.selection,
                    "Bone creation context changed"
                );
                ensure!(
                    point.x.is_finite() && point.y.is_finite(),
                    "Invalid pointer position"
                );
                stroke.move_to(point);
                let changed = self.finish_bone_stroke(token.binding, &stroke)?;
                self.hover_bone_chain(token.binding, Some(point));
                return Ok(ViewportInputUpdate {
                    model_changed: changed,
                    capture: None,
                });
            }
            CanvasInput::Move {
                point,
                left_down: true,
            } if point.x.is_finite() && point.y.is_finite() => {
                let was_on_bone = stroke.parent_hit.is_some();
                stroke.move_to(point);
                if was_on_bone && stroke.dragged {
                    self.active_session_mut()
                        .unwrap()
                        .modeling
                        .tools
                        .clear_hover();
                }
            }
            CanvasInput::ModifiersChanged { shift, alt } => {
                stroke.selection_operation = SelectionOperation::from_modifiers(shift, alt);
            }
            CanvasInput::Leave => {}
            _ => {
                self.cancel_viewport_interaction(token);
                return Ok(Default::default());
            }
        }
        Ok(ViewportInputUpdate {
            capture: Some(token),
            model_changed: false,
        })
    }

    fn finish_bone_stroke(
        &mut self,
        binding: ViewportBinding,
        stroke: &BoneStroke,
    ) -> Result<bool> {
        let frame = self.displayed_modeling_frame(binding).unwrap();
        let doc = self.document().unwrap();
        let scene = &frame.geometry;
        let transform = frame.transform;
        let start = transform.to_model(stroke.start);
        let states = doc.object_state_index();
        if stroke.pick_meshes {
            let meshes = &self.bone_chain.as_ref().unwrap().meshes;
            if stroke.dragged {
                let region = SelectionRegion::rectangle(stroke.start, stroke.current);
                let hits = scene.meshes_in_region(transform, &states, Some(&region));
                stroke
                    .selection_operation
                    .apply(&mut self.bone_chain.as_mut().unwrap().meshes, hits);
            } else {
                let hit = scene.selectable_mesh_at(start, meshes, &states);
                let meshes = &mut self.bone_chain.as_mut().unwrap().meshes;
                if let Some(hit) = hit {
                    let operation = if stroke.selection_operation == SelectionOperation::Remove {
                        SelectionOperation::Remove
                    } else {
                        SelectionOperation::Add
                    };
                    operation.click(meshes, hit);
                } else {
                    meshes.clear();
                }
            }
            return Ok(false);
        }
        if let Some(object) = &stroke.parent_hit {
            self.active_session_mut()
                .unwrap()
                .document
                .select_object(object.clone())?;
            return Ok(true);
        }
        let meshes = &self.bone_chain.as_ref().unwrap().meshes;
        let placement = stroke
            .selection
            .as_ref()
            .filter(|object| matches!(object.kind, ObjectKind::Part | ObjectKind::Bone));
        let parent = placement
            .filter(|o| o.kind == ObjectKind::Bone)
            .map(|o| {
                scene
                    .skeleton
                    .worlds
                    .get(&o.id)
                    .copied()
                    .ok_or_else(|| anyhow!("The parent bone is unavailable"))
            })
            .transpose()?;
        let end = if stroke.dragged {
            transform.to_model(stroke.current)
        } else {
            start
        };
        let plan = doc.plan_drawn_bone(placement, meshes, start, end, parent)?;
        let result = self.execute_scene_object_creation(binding.document, &plan)?;
        let bone = result.suggested_selection[0].clone();
        let doc = &mut self.active_session_mut().unwrap().document;
        let next = if stroke.siblings {
            placement.cloned().unwrap_or_else(|| {
                ObjectRef::new(
                    ObjectKind::Part,
                    doc.skeletal_document()
                        .bone_record(&bone.id)
                        .unwrap()
                        .part_id
                        .as_str(),
                )
            })
        } else {
            bone
        };
        doc.select_object(next)?;
        let version = doc.session.version();
        let chain = self.bone_chain.as_mut().unwrap();
        chain.version = version;
        chain.meshes.clear();
        Ok(true)
    }

    pub(crate) fn add_bone_chain_overlay(
        &self,
        frame: &CanvasFrame,
        overlay: &mut OverlaySnapshot,
    ) {
        let chain = self.bone_chain.as_ref().unwrap();
        let transform = frame.transform;
        for mesh in &chain.meshes {
            if let Some(m) = frame.geometry.mesh(&mesh.id) {
                overlay.accent_lines.extend(
                    m.boundary()
                        .map(|(a, b)| (transform.to_viewport(a), transform.to_viewport(b))),
                );
            }
        }
        if let Some(stroke) = &chain.stroke {
            if stroke.pick_meshes {
                if stroke.dragged {
                    overlay.marquee = Some((stroke.start, stroke.current));
                    overlay.feedback.active_gesture = Some(CanvasGestureKind::BoxSelect);
                    overlay.feedback.selection_operation = Some(stroke.selection_operation.into());
                }
            } else if stroke.parent_hit.is_none() {
                let tip = if stroke.dragged {
                    stroke.current
                } else {
                    stroke.start
                };
                overlay.bones.push(OverlayBone {
                    display_color: None,
                    origin: stroke.start,
                    tip,
                    selected: true,
                    hovered: false,
                    icon_angle: 0.,
                    icon_size: 1.,
                    scale_y: 1.,
                    icon_order: usize::MAX,
                    constrained: false,
                    zoom: transform.scale,
                    foreground: true,
                    color: None,
                    icon: String::new(),
                });
            }
        }
    }
}
