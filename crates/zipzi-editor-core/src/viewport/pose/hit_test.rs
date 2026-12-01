use super::*;

impl CanvasBone {
    pub(super) fn modeling_gizmo_at(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Option<BoneHandle> {
        if let Some(handle) = self.transform_hit(frame.transform, point) {
            return Some(handle);
        }
        if document.property_scope(&self.object) == PropertyScope::Object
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
    ) -> Option<BoneHandle> {
        self.modeling_gizmo_at(document, frame, point).or_else(|| {
            if !check_body {
                return None;
            }
            let (bone, handle) = modeling_bone_surface_at(document, tools, frame, point)?;
            (bone.object == self.object).then_some(handle)
        })
    }
}

pub(super) fn modeling_bone_surface_at<'a>(
    document: &Document,
    tools: &crate::tools::ToolController,
    frame: &'a CanvasFrame,
    point: ViewportPoint,
) -> Option<(&'a CanvasBone, BoneHandle)> {
    let (bone, class, _, _) = frame
        .geometry
        .bone_hits(
            point,
            frame.transform,
            &document.object_state_index(),
            &document.context().selections,
            tools.deformer_visibility_for(frame),
        )
        .next()?;
    let HitTarget::Object(object) = tools.canvas_hit(document, frame, point)? else {
        return None;
    };
    (bone.object == object).then_some((bone, bone_surface_handle(class)))
}

fn bone_surface_handle(class: u8) -> BoneHandle {
    if class == 0 {
        BoneHandle::Joint
    } else {
        BoneHandle::Rotation
    }
}

pub(super) fn animation_bone_at<'a>(
    skeleton: &'a CanvasSkeleton,
    transform: ViewportTransform,
    point: ViewportPoint,
    states: &ObjectStateIndex,
    selection: Option<&ObjectRef>,
) -> Option<(&'a CanvasBone, Option<BoneHandle>)> {
    let selected =
        |bone: &CanvasBone| selection == Some(&bone.object) && states.state(&bone.object).visible();
    if let Some(bone) = skeleton.bones.iter().find(|bone| selected(bone))
        && let Some(handle) = bone.transform_hit(transform, point)
    {
        return Some((bone, Some(handle)));
    }
    let (bone, class, _, _) = skeleton
        .hits(point, transform, states, |_| true, true)
        .next()?;
    let handle =
        (class == 1 || !states.is_locked(&bone.object)).then(|| bone_surface_handle(class));
    Some((bone, handle))
}
