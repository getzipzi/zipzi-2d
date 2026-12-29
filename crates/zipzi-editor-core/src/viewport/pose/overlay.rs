use super::super::bone_handles::BoneGizmo;
use super::*;

impl BoneTransform {
    fn values(self, bone: &CanvasBone) -> String {
        let p = bone.local;
        match self {
            Self::Translate => format!("X {:.2}  Y {:.2}", p.x, p.y),
            Self::Rotate => format!("{:.2}°", p.rotation),
            Self::Scale => format!("X {:.3}×  Y {:.3}×", p.scale_x, p.scale_y),
            Self::Shear => format!("←→ X {:.2}°  ↑↓ Y {:.2}°", p.shear_x, p.shear_y),
        }
    }
}

impl BoneGizmo {
    fn for_pose(mode: Option<BoneTransform>, drag: Option<&PoseDrag>) -> Self {
        if let Some(PoseControl::Bone { handle, drag }) = drag.map(|d| &d.control)
            && handle.is_shear()
        {
            Self::Shear {
                captured_radius: drag.as_ref().and_then(BoneDrag::shear_y_radius),
            }
        } else if mode == Some(BoneTransform::Shear) {
            Self::Shear {
                captured_radius: None,
            }
        } else {
            Self::Full
        }
    }
}

impl PoseDrag {
    fn bone_cursor(
        &self,
        bone: &CanvasBone,
        transform: ViewportTransform,
        out: &mut OverlaySnapshot,
    ) -> Option<BoneHandle> {
        let PoseControl::Bone { handle, drag } = &self.control else {
            return None;
        };
        out.feedback.pivot_inverse_blocked = self.inverse_blocked;
        out.feedback.active_gesture = Some(handle.gesture());
        handle.hint(
            handle.cursor_angle(
                bone,
                transform,
                drag.as_ref().map_or(self.press, BoneDrag::cursor_point),
            ),
            out,
        );
        out.feedback.pose_handle_label = Some((
            drag.as_ref().map_or(self.press, BoneDrag::cursor_point),
            handle.gesture(),
        ));
        Some(*handle)
    }
}

impl Editor {
    pub(in crate::viewport) fn add_animation_bone_overlay(
        &self,
        identity: AnimationViewportIdentity,
        geometry: &AnimationCanvasGeometry,
        transform: ViewportTransform,
        hovered: Option<&crate::viewport::objects::AnimationHover>,
        out: &mut OverlaySnapshot,
    ) {
        let document = self.document().unwrap();
        let model = document.model();
        let states = document.object_state_index();
        let selection = self.workspace_selection();
        let animation = self.animation().unwrap();
        let show_handles = self.active_tool() == ToolId::Select && animation.shows_pose_handles();
        let mode = self.bone_transform(identity.binding);
        let show_bones =
            self.regular_deformers_visible(identity.binding, crate::ControlLayer::Bones);
        for bone in &geometry.skeleton.bones {
            let selected = selection.contains(&bone.object);
            if !self.viewport_contains(identity.binding, &bone.object)
                || !states.state(&bone.object).visible()
                || (!show_bones && !selected)
            {
                continue;
            }
            let hover = hovered.filter(|hit| hit.object == bone.object);
            let mut shape = bone.overlay(transform, selected, hover.is_some());
            shape.display_color =
                crate::property::display_color::read(&model, bone.object.kind, &bone.object.id);
            out.bones.push(shape);
            if selection.last() == Some(&bone.object)
                && let Some(mode) = mode
            {
                out.feedback.pose_label = Some(format!(
                    "{} · {} · {:.3} s",
                    document.object_index().name(&bone.object),
                    mode.values(bone),
                    animation.edit_time
                ));
            }
            if show_handles && selection.last() == Some(&bone.object) {
                let time = animation.edit_time;
                let drag = self
                    .pose_drag
                    .as_ref()
                    .filter(|d| d.owner.binding == identity.binding && d.object == bone.object);
                bone.transform_overlay(
                    transform,
                    &geometry.skeleton,
                    document,
                    BoneGizmo::for_pose(mode, drag),
                    |h| {
                        ensure!(animation.motion.is_some(), "Select a motion to pose a bone");
                        self.bone_write_target(&bone.object, h, time).map(|_| ())
                    },
                    out,
                );
                if let Some(drag) = drag {
                    drag.bone_cursor(bone, transform, out);
                } else if let Some((handle, angle)) = hover.and_then(|h| h.handle) {
                    handle.hint(angle, out);
                    if let Some(point) = self
                        .viewport_presentation(identity.binding.viewport)
                        .and_then(|v| v.animation_pointer)
                    {
                        out.feedback.pose_handle_label = Some((point, handle.gesture()));
                    }
                }
            }
        }
    }

    pub(crate) fn add_modeling_pose_overlay(&self, frame: &CanvasFrame, out: &mut OverlaySnapshot) {
        let Some(session) = self.active_session() else {
            return;
        };
        if session.active_tool() != ToolId::Select || self.manual_active() {
            return;
        }
        let document = session.document();
        let Some(bone) = frame.geometry.skeleton.bones.iter().find(|b| {
            document.context().selection.as_ref() == Some(&b.object)
                && frame.geometry.in_isolation_scope(&b.object)
                && document.object_state_index().state(&b.object).visible()
        }) else {
            return;
        };
        let mode = self.bone_transform(frame.version.binding);
        let drag = self
            .pose_drag
            .as_ref()
            .filter(|d| d.owner.binding == frame.version.binding && d.object == bone.object);
        let scope = document.property_scope(&bone.object);
        let view = document.parameter_timeline();
        bone.transform_overlay(
            frame.transform,
            &frame.geometry.skeleton,
            document,
            BoneGizmo::for_pose(mode, drag),
            self.modeling_handle_access(
                document,
                &bone.object,
                &scope,
                view.as_ref(),
                frame.version.binding,
            ),
            out,
        );
        let label = match scope {
            _ if self.edit_target() == EditTarget::Character
                && !matches!(scope, PropertyScope::Shape { .. }) =>
            {
                view.map(|v| format!("{} = {}", v.context.axis.name, v.cursor))
                    .unwrap_or_default()
            }
            PropertyScope::Object => {
                if out.bone_ring.is_some()
                    && let Some(position) = bone.length_handle(
                        frame.transform,
                        frame.geometry.skeleton.worlds[&bone.object.id],
                    )
                {
                    let editable = out.feedback.bone_handle_restrictions.length.is_none();
                    out.bone_length_handle = Some((position, editable));
                }
                "Setup pose".into()
            }
            PropertyScope::Shape { groups } => {
                let model = document.model();
                let labels = groups
                    .iter()
                    .filter_map(|g| {
                        let b = model.scene_binding(&g.binding)?;
                        let layout = zipzi_core::function::GridLayout::new(&b.axes);
                        let slot = layout.scene_slot(g.samples.as_ref()?, &b.track)?;
                        Some(
                            layout
                                .coordinates(slot)?
                                .map(|(axis, sample)| {
                                    let name = model
                                        .parameter(&axis.parameter_id)
                                        .map_or(axis.parameter_id.as_str(), |param| {
                                            param.name.as_str()
                                        });
                                    format!("{name} = {}", sample.value)
                                })
                                .collect::<Vec<_>>()
                                .join(", "),
                        )
                    })
                    .collect::<Vec<_>>();
                if labels.is_empty() {
                    "Select a parameter sample".into()
                } else {
                    labels.join(" · ")
                }
            }
            _ => "Locate or create a parameter keyform".into(),
        };
        let name = document.object_index().name(&bone.object).to_owned();
        let mut text = match mode {
            Some(mode) => format!("{label} · {name} · {}", mode.values(bone)),
            None => format!("{label} · {name}"),
        };
        if let Some(drag) = drag
            && let PoseTarget::Parameter { edit, .. } = &drag.target
        {
            for summary in edit.layout_previews() {
                text.push_str(" · ");
                text.push_str(&summary);
            }
        }
        out.feedback.pose_label = Some(text.clone());
        if let Some(drag) = drag
            && let Some(handle) = drag.bone_cursor(bone, frame.transform, out)
        {
            out.feedback.pose_label = Some(format!("{text} · {}", handle.label()));
        } else if let Some((binding, point)) = session.modeling.tools.pointer
            && binding == frame.version.binding
            && let Some(handle) = bone.modeling_handle_at(
                document,
                &session.modeling.tools,
                frame,
                point,
                out.bones.iter().any(|b| b.selected && b.hovered),
                self.bone_transform(binding),
            )
        {
            handle.hint(handle.cursor_angle(bone, frame.transform, point), out);
            out.feedback.pose_handle_label = Some((point, handle.gesture()));
            if let Some(label) = &mut out.feedback.pose_label {
                label.push_str(" · ");
                label.push_str(handle.label());
            }
        }
    }
}
