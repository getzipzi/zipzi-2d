//! Explicit Select submodes and keyboard input share the pointer pose write targets.
use super::*;
use crate::picking::CanvasSkeleton;
use zipzi_core::skeleton::BoneChannel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoneTransform {
    Translate,
    Rotate,
    Scale,
    Shear,
}

impl CommandId {
    pub fn bone_transform(self) -> Option<BoneTransform> {
        Some(match self {
            Self::BoneTranslate => BoneTransform::Translate,
            Self::BoneRotate => BoneTransform::Rotate,
            Self::BoneScale => BoneTransform::Scale,
            Self::BoneShear => BoneTransform::Shear,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NudgeDirection {
    Left,
    Right,
    Up,
    Down,
}

impl BoneTransform {
    fn handles(self) -> &'static [BoneHandle] {
        use BoneHandle::*;
        match self {
            Self::Translate => &[Joint],
            Self::Rotate => &[Rotation],
            Self::Scale => &[ScaleX, ScaleY(1)],
            Self::Shear => &[ShearX, ShearY],
        }
    }

    fn step(self, direction: NudgeDirection) -> (BoneHandle, [f64; 2]) {
        use NudgeDirection::*;
        let vertical = matches!(direction, Up | Down);
        let sign = if matches!(direction, Right | Up) {
            1.
        } else {
            -1.
        };
        let handles = self.handles();
        match self {
            Self::Translate => (handles[0], if vertical { [0., sign] } else { [sign, 0.] }),
            Self::Rotate => (handles[0], [if vertical { sign } else { -sign }, 0.]),
            Self::Scale => (handles[vertical as usize], [sign * 0.01, 0.]),
            Self::Shear => (handles[vertical as usize], [sign, 0.]),
        }
    }
}

impl Editor {
    pub(crate) fn can_transform_bone(&self, binding: ViewportBinding) -> bool {
        self.viewport_binding_valid(binding)
            && !self.gesture_active()
            && !self.viewport_interaction_active()
            && !self.manual_active()
            && !self.picking_weight_bones()
            && !self.bone_chain_active_for(binding)
            && !self.cursor_physics_active()
            && self.timeline_edit().is_none()
            && self
                .document()
                .is_some_and(|doc| !doc.has_pending_edit() && !doc.linked_preview())
            && match (binding.kind, self.edit_target()) {
                (ViewportKind::Modeling, EditTarget::Setup | EditTarget::Character) => true,
                (ViewportKind::Animation, EditTarget::Motion) => {
                    self.motion_head_editable()
                        && self
                            .animation()
                            .is_some_and(|a| a.preview_mode == AnimationPreviewMode::Editing)
                }
                _ => false,
            }
    }

    pub(crate) fn primary_pose_bone(&self, binding: ViewportBinding) -> Option<&ObjectRef> {
        let selection = self.workspace_selection();
        let object = selection.last()?;
        (selection.iter().all(|o| o.kind == ObjectKind::Bone)
            && self.viewport_contains(binding, object)
            && self.document()?.object_state(object).visible())
        .then_some(object)
    }

    fn transform_bone(
        &self,
        binding: ViewportBinding,
    ) -> Result<(BoneTransform, &CanvasBone, &CanvasSkeleton)> {
        ensure!(
            self.can_transform_bone(binding),
            "Finish editing or pause on a writable frame"
        );
        let mode = self
            .bone_transform(binding)
            .ok_or_else(|| anyhow!("Choose a bone transform"))?;
        let object = self
            .primary_pose_bone(binding)
            .ok_or_else(|| anyhow!("Select a visible bone"))?;
        let skeleton = match binding.kind {
            ViewportKind::Modeling => {
                self.validate_modeling_press(binding)?;
                &self
                    .displayed_modeling_frame(binding)
                    .unwrap()
                    .geometry
                    .skeleton
            }
            ViewportKind::Animation => {
                &self
                    .current_pose_geometry(binding)
                    .ok_or_else(|| anyhow!("Wait for the current motion frame"))?
                    .0
                    .skeleton
            }
        };
        let bone = skeleton
            .bones
            .iter()
            .find(|b| &b.object == object)
            .ok_or_else(|| anyhow!("The selected bone is unavailable"))?;
        Ok((mode, bone, skeleton))
    }

    pub(crate) fn key_bone_transform(&mut self, binding: ViewportBinding) -> Result<()> {
        self.sync_runtime()?;
        self.ensure_authoring_session(binding.document, "Viewport")?;
        ensure!(self.motion_head_editable(), "Pause on an editable motion");
        let (mode, bone, skeleton) = self.transform_bone(binding)?;
        let object = bone.object.clone();
        let doc = self.document().unwrap();
        doc.ensure_editable(std::slice::from_ref(&object))?;
        let mut channels = Vec::<BoneChannel>::new();
        for &handle in mode.handles() {
            bone.handle_access(skeleton, doc)(handle)?;
            self.bone_write_target(&object, handle, self.animation().unwrap().edit_time)?;
            channels.extend_from_slice(handle.channels());
        }
        self.key_motion_objects(binding, vec![object], &channels)
    }

    fn transform_target(
        &self,
        binding: ViewportBinding,
        bone: &CanvasBone,
        handle: BoneHandle,
    ) -> Result<PoseTarget> {
        let object = &bone.object;
        Ok(match binding.kind {
            ViewportKind::Modeling => self.modeling_bone_target(bone, handle)?,
            ViewportKind::Animation => {
                let animation = self.animation().unwrap();
                let (keys, time) = self.bone_write_target(object, handle, animation.edit_time)?;
                PoseTarget::Animation {
                    previous_selection: None,
                    motion: animation.motion.as_ref().unwrap().clip_id.clone(),
                    time,
                    deferred: None,
                    keys,
                    draft: None,
                }
            }
        })
    }

    pub fn begin_bone_nudge(
        &mut self,
        binding: ViewportBinding,
        direction: NudgeDirection,
        step: f64,
    ) -> Result<BoneNudge> {
        self.sync_runtime()?;
        let (mode, bone, skeleton) = self.transform_bone(binding)?;
        let document = self.document().unwrap();
        let (handle, mut delta) = mode.step(direction);
        bone.handle_access(skeleton, document)(handle)?;
        let object = bone.object.clone();
        if handle == BoneHandle::Joint
            && let Some(id) = &document.model().bone(&object.id).unwrap().parent_id
        {
            // Subtract transformed points to remove the parent's translation.
            let parent = skeleton.worlds[id];
            let origin = skeleton.worlds[&object.id].origin;
            let local = parent.authoring_point(origin).unwrap();
            let translated = parent
                .authoring_point([origin[0] + delta[0], origin[1] + delta[1]])
                .ok_or_else(|| anyhow!("Cannot translate in the displayed parent space"))?;
            delta = std::array::from_fn(|i| translated[i] - local[i]);
        }
        let baseline = handle.baseline(bone);
        let target = self.transform_target(binding, bone, handle)?;
        let update = self.start_pose_drag(
            binding,
            object,
            ViewportPoint::default(),
            PoseControl::Nudge(handle),
            target,
        )?;
        let mut held = BoneNudge {
            owner: update.capture.unwrap(),
            baseline,
            delta,
            total: 0.,
        };
        held.advance(self, step)?;
        Ok(held)
    }
}

/// A key hold owns exactly one pose candidate, even across repeated presentations.
pub struct BoneNudge {
    owner: ViewportInteractionToken,
    baseline: [f32; 2],
    delta: [f64; 2],
    total: f64,
}

impl BoneNudge {
    pub fn binding(&self) -> ViewportBinding {
        self.owner.binding
    }

    pub fn advance(&mut self, editor: &mut Editor, step: f64) -> Result<()> {
        self.total += step;
        self.update(editor, false)
    }

    pub fn finish(self, editor: &mut Editor) -> Result<()> {
        self.update(editor, true)
    }

    pub fn cancel(self, editor: &mut Editor) {
        editor.cancel_viewport_interaction(self.owner);
    }

    fn update(&self, editor: &mut Editor, finish: bool) -> Result<()> {
        let result = (|| {
            editor.sync_runtime()?;
            ensure!(
                editor.viewport_interaction_valid(self.owner),
                "The pose target changed"
            );
            let values = std::array::from_fn(|i| {
                let value = (f64::from(self.baseline[i]) + self.delta[i] * self.total) as f32;
                (value != self.baseline[i]).then_some(value)
            });
            ensure!(
                values.iter().flatten().all(|v| v.is_finite()),
                "Invalid bone pose"
            );
            let mut drag = editor.pose_drag.take().unwrap();
            let PoseControl::Nudge(handle) = drag.control else {
                unreachable!()
            };
            let result = drag.write_bone(editor, handle, values, finish);
            editor.pose_drag = Some(drag);
            result.map(|_| ())
        })();
        if finish || result.is_err() {
            editor.cancel_viewport_interaction(self.owner);
        }
        result
    }
}

impl Editor {
    pub(in crate::viewport) fn pose_shift(&mut self, owner: ViewportInteractionToken, shift: bool) {
        if let Some(drag) = self.pose_drag.as_mut().filter(|drag| drag.owner == owner) {
            drag.shift = shift;
        }
    }

    pub(in crate::viewport) fn bone_nudge_active(&self) -> bool {
        self.pose_drag
            .as_ref()
            .is_some_and(|drag| matches!(drag.control, PoseControl::Nudge(_)))
    }

    pub(in crate::viewport) fn begin_transform_press(
        &mut self,
        frame: &CanvasFrame,
        point: ViewportPoint,
        shift: bool,
    ) -> Result<Option<ViewportInputUpdate>> {
        let binding = frame.version.binding;
        let mode = self.bone_transform(binding).unwrap();
        let session = self.active_session().unwrap();
        let tools = &session.modeling.tools;
        let document = session.document();
        let modeling = binding.kind == ViewportKind::Modeling;
        let picked = if modeling {
            tools.canvas_hit(document, frame, point)
        } else {
            self.animation_select_hit(frame, point)
        };
        let hit = self.viewport_bone_at(frame, point, || picked.clone());
        let empty = picked.is_none() && hit.is_none();
        let (object, precise) = if let Some((bone, handle)) = hit {
            let selected = self.workspace_selection().last() == Some(&bone.object);
            let precise = handle == BoneHandle::Joint
                || (selected
                    && if modeling {
                        bone.modeling_gizmo_at(document, frame, point).is_some()
                    } else {
                        bone.transform_hit(frame.transform, point).is_some()
                    });
            (bone.object.clone(), precise.then_some(handle))
        } else if empty && let Some(primary) = self.primary_pose_bone(binding) {
            (primary.clone(), None)
        } else {
            if picked
                .as_ref()
                .is_some_and(|hit| hit.object().kind != ObjectKind::Bone)
            {
                self.set_bone_transform(binding, None);
            }
            return Ok(None);
        };
        ensure!(
            self.can_transform_bone(binding),
            "Finish editing or pause on a writable frame"
        );
        if !modeling {
            self.current_pose_geometry(binding)
                .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        }
        let selected = self.workspace_selection();
        let click = if shift && !empty {
            let mut toggle = selected.to_vec();
            if let Some(index) = toggle.iter().position(|o| o == &object) {
                toggle.remove(index);
            } else {
                toggle.push(object.clone());
            }
            Some(toggle)
        } else if empty && !shift {
            Some(Vec::new())
        } else {
            None
        };
        let (selection, previous_selection) = bone_press_selection(selected, &object);
        if selection != selected {
            self.select_workspace_objects(binding.document, selection)?;
        }
        let handle = if mode == BoneTransform::Shear {
            BoneHandle::ShearX
        } else {
            precise.unwrap_or(mode.handles()[0])
        };
        let update = self.start_pose_drag(
            binding,
            object,
            point,
            PoseControl::Bone { handle, drag: None },
            PoseTarget::Pending {
                frame: frame.clone(),
                choose_scale_axis: precise.is_none() && mode == BoneTransform::Scale,
                previous_selection,
                click,
                time: (!modeling).then(|| self.animation().unwrap().edit_time),
            },
        )?;
        self.pose_shift(update.capture.unwrap(), shift);
        Ok(Some(update))
    }
}

impl PoseDrag {
    pub(super) fn resolve_transform_press(
        &mut self,
        editor: &mut Editor,
        point: ViewportPoint,
        finish: bool,
    ) -> Result<bool> {
        let PoseTarget::Pending {
            frame,
            choose_scale_axis,
            click,
            previous_selection,
            ..
        } = &mut self.target
        else {
            unreachable!()
        };
        if !BoneDrag::exceeds_threshold(self.press, point) {
            if finish && let Some(selection) = click.take() {
                editor.select_workspace_objects(self.owner.binding.document, selection)?;
            }
            return Ok(false);
        }
        let PoseControl::Bone { handle, drag } = &mut self.control else {
            unreachable!()
        };
        if *handle == BoneHandle::ShearX {
            *click = None;
            return Ok(false);
        }
        let skeleton = &frame.geometry.skeleton;
        let bone = skeleton
            .bones
            .iter()
            .find(|b| b.object == self.object)
            .ok_or_else(|| anyhow!("Bone is no longer visible"))?;
        if *choose_scale_axis {
            *handle = bone.scale_axis(frame.transform, self.press, point);
        }
        let doc = editor.document().unwrap();
        bone.handle_access(skeleton, doc)(*handle)?;
        *drag = Some(BoneDrag::new(
            *handle,
            self.press,
            frame.transform,
            bone,
            skeleton,
            &doc.model(),
        )?);
        let mut target = editor.transform_target(self.owner.binding, bone, *handle)?;
        match &mut target {
            PoseTarget::Parameter {
                previous_selection: s,
                ..
            }
            | PoseTarget::Modeling {
                previous_selection: s,
                ..
            }
            | PoseTarget::Animation {
                previous_selection: s,
                ..
            } => *s = previous_selection.take(),
            PoseTarget::Pending { .. } => unreachable!(),
        }
        self.target = target;
        Ok(true)
    }
}
