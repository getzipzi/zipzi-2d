use super::*;

impl CanvasBone {
    pub(super) fn modeling_gizmo_at(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
        mode: Option<BoneTransform>,
    ) -> Option<BoneHandle> {
        if let Some(handle) = self.transform_hit(frame, point, mode) {
            return Some(handle);
        }
        if mode != Some(BoneTransform::Shear)
            && !document.character_axis_active()
            && document.property_scope(&self.object) == PropertyScope::Object
            && self
                .length_handle(
                    frame.transform,
                    frame.geometry.skeleton.worlds[&self.object.id],
                )
                .is_some_and(|tip| distance2(point, tip) <= 5_f32.powi(2))
        {
            return Some(BoneHandle::Length);
        }
        None
    }

    pub(super) fn modeling_handle_at(
        &self,
        document: &Document,
        tools: &crate::tools::ToolController,
        frame: &CanvasFrame,
        point: ViewportPoint,
        check_body: bool,
        mode: Option<BoneTransform>,
    ) -> Option<BoneHandle> {
        self.modeling_gizmo_at(document, frame, point, mode)
            .or_else(|| {
                if !check_body || mode == Some(BoneTransform::Shear) {
                    return None;
                }
                let (bone, handle) = modeling_bone_surface_at(document, tools, frame, point)?;
                (bone.object == self.object).then_some(surface_mode(handle, mode))
            })
    }
}

pub(super) fn modeling_bone_surface_at<'a>(
    document: &Document,
    tools: &crate::tools::ToolController,
    frame: &'a CanvasFrame,
    point: ViewportPoint,
) -> Option<(&'a CanvasBone, BoneHandle)> {
    bone_surface_at(
        document,
        frame,
        point,
        &document.context().selections,
        tools.deformer_visibility_for(frame),
        || tools.canvas_hit(document, frame, point),
    )
}

fn bone_surface_at<'a>(
    document: &Document,
    frame: &'a CanvasFrame,
    point: ViewportPoint,
    selection: &[ObjectRef],
    visibility: DeformerVisibility,
    pick: impl FnOnce() -> Option<HitTarget>,
) -> Option<(&'a CanvasBone, BoneHandle)> {
    let (bone, class, _, _) = frame
        .geometry
        .bone_hits(
            point,
            frame.transform,
            &document.object_state_index(),
            selection,
            visibility,
        )
        .next()?;
    let HitTarget::Object(object) = pick()? else {
        return None;
    };
    (object == bone.object).then_some((bone, bone_surface_handle(class)))
}

fn surface_mode(direct: BoneHandle, mode: Option<BoneTransform>) -> BoneHandle {
    match (direct, mode) {
        (BoneHandle::Joint, _) | (_, Some(BoneTransform::Translate)) => BoneHandle::Joint,
        (_, Some(BoneTransform::Scale)) => BoneHandle::ScaleX,
        _ => direct,
    }
}

pub(super) fn bone_surface_handle(class: u8) -> BoneHandle {
    if class == 0 {
        BoneHandle::Joint
    } else {
        BoneHandle::Rotation
    }
}

impl Editor {
    /// Selected handles take priority over the ordinary object under the pointer.
    /// The flag distinguishes a precise grip from the bone surface.
    pub(in crate::viewport) fn viewport_bone_at<'a>(
        &self,
        frame: &'a CanvasFrame,
        point: ViewportPoint,
        pick: impl FnOnce() -> Option<HitTarget>,
    ) -> Option<(&'a CanvasBone, BoneHandle, bool)> {
        let session = self.active_session()?;
        let document = session.document();
        let modeling = frame.version.binding.kind == ViewportKind::Modeling;
        let selection = self.workspace_selection();
        let selected = if modeling {
            document.context().selection.as_ref()
        } else {
            selection.last()
        };
        let selected = selected.filter(|o| {
            o.kind == ObjectKind::Bone
                && frame.geometry.in_isolation_scope(o)
                && document.object_state(o).visible()
        });
        let mode = self.bone_transform(frame.version.binding);
        if let Some(bone) = selected.and_then(|object| {
            frame
                .geometry
                .skeleton
                .bones
                .iter()
                .find(|b| &b.object == object)
        }) {
            let handle = if modeling {
                bone.modeling_gizmo_at(document, frame, point, mode)
            } else if self.active_tool() == ToolId::Select && self.animation()?.shows_pose_handles()
            {
                bone.transform_hit(frame, point, mode)
            } else {
                None
            };
            if let Some(handle) = handle {
                return Some((bone, handle, true));
            }
        }
        let tools = &session.modeling.tools;
        let visibility = if modeling {
            tools.deformer_visibility_for(frame)
        } else {
            self.animation_visibility(frame.version.binding)
        };
        let hit = bone_surface_at(document, frame, point, selection, visibility, pick)?;
        if modeling && tools.pick_glue_label(document, frame, point).is_some() {
            return None;
        }
        Some((hit.0, surface_mode(hit.1, mode), false))
    }
}
