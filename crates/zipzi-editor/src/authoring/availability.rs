//! Shared presentation of native capability states and typed planning failures.
use super::*;
use zipzi_editor_core::{AuthoringAction, ObjectAuthoringCapabilities};
pub(crate) fn reason_message(code: &str) -> Option<String> {
    let key = match code {
        "INVALID_KEYS" | "DUPLICATE_KEY" => "binding.invalid_keys",
        "OUTSIDE_GRID_DOMAIN" => "binding.outside_domain",
        "AXIS_REDUCTION_REQUIRED" => "binding.reduction_required",
        "BINDING_CONFLICT" => "binding.conflict",
        "MISSING_BINDING" | "MISSING_AXIS" | "MISSING_SAMPLE" => "binding.missing",
        "OFFSCREEN_MAPPING_REQUIRES_CONVERSION" => "binding.offscreen_mapping",
        "OBJECT_LOCKED" => "authoring.locked",
        "OBJECT_REFERENCED" => "authoring.referenced",
        "STALE_CONTENT" | "CANCELLED" | "STALE_HANDLE" => "texture.stale_load",
        "AUTHORING_CANDIDATE_ACTIVE" => "authoring.candidate_active",
        "MISSING_OBJECT" => "authoring.missing_object",
        "MISSING_POSE_OWNER" => "authoring.pose_owner_required",
        "CHOOSE_PHYSICS_NODE" => "authoring.choose_output_node",
        "DUPLICATE_POSE_PART" => "authoring.pose_duplicate_part",
        "DUPLICATE_POSE_LINK" => "authoring.pose_duplicate_link",
        "MISSING_EXPRESSION" => "authoring.expression_context",
        "ANIMATION_ORDER_ONLY" => "authoring.animation_order_only",
        "NO_CHANGE" => "authoring.no_change",
        "PHYSICS_CHAIN_TOO_SHORT" => "authoring.physics_chain_too_short",
        "PHYSICS_NODE_IN_USE" => "authoring.physics_node_in_use",
        "PHYSICS_ROOT_NODE" => "authoring.physics_root_node",
        "PALETTE_DEFORMATION_SIBLINGS" => "authoring.step_deformation_siblings",
        "OFFSCREEN_REQUIRES_PART" => "authoring.move_requires_part",
        "DUPLICATE_OWNER" => "authoring.move_offscreen_owner",
        "OFFSCREEN_REBIND_REQUIRES_CONVERSION" => "authoring.move_requires_conversion",
        "CDI_GROUP_CYCLE" | "PART_CYCLE" | "RELATION_CYCLE" | "BONE_CYCLE" => {
            "authoring.move_cycle"
        }
        "BONE_PARENT_PART_MISMATCH" => "authoring.bone_parent_part",
        "BONE_SETUP_NOT_PRESERVED" => "authoring.bone_parent_setup",
        "DRIVEN_BONE_PRESERVATION_UNPROVEN" | "DRIVEN_WARP_PRESERVATION_UNPROVEN" => {
            "reparent.keep_children_driven"
        }
        "BONE_PRESERVATION_TOLERANCE"
        | "WARP_PRESERVATION_TOLERANCE"
        | "DEFORMER_PRESERVATION_TOLERANCE" => "reparent.keep_children_tolerance",
        "BONE_PRESERVATION_CAPACITY" | "WARP_PRESERVATION_CAPACITY" => {
            "reparent.keep_children_capacity"
        }
        "SKINNING_REQUIRES_REFERENCE" | "WARP_UNBIND_BEFORE_REPARENT" => "reparent.unbind",
        "ATTACHMENT_OWNS_GEOMETRY" => "reparent.attachment_geometry",
        "BONE_UNDER_WARP" => "reparent.blocked_by_warp",
        "REPARENT_MOTION_SPACE" => "reparent.motion_axes",
        "SUBTREE_CONVERSION_UNPROVEN" => "reparent.subtree_unproven",
        "NONLINEAR_PARENT_UNPROVEN" => "reparent.nonlinear_unproven",
        "PARAMETER_DOMAIN_UNPROVEN" => "reparent.domain_unproven",
        "SINGULAR_PARENT" => "reparent.singular",
        "REPARENT_TOLERANCE_EXCEEDED" => "reparent.tolerance_exceeded",
        "STALE_PLAN" | "STALE_VERSION" => "authoring.move_stale",
        "AUTHORING_CANCELLED" => "reparent.cancelled",
        "EXPECTED_DEFORMATION_MEMBERS" => "authoring.deformation_context",
        "DEFORMER_GROUP_DIFFERENT_PARENTS" => "authoring.deformer_group_parents",
        "BONE_GROUP_UNDER_WARP_UNPROVEN" => "authoring.bone_group_under_warp",
        "BONE_GROUP_REFLECTION_UNPROVEN" => "authoring.bone_group_reflection",
        "BONE_SCALE_CLAMP_UNPROVEN" => "reparent.bone_scale_clamp",
        _ => return None,
    };
    Some(t!(key).into_owned())
}
fn failure(error: &anyhow::Error) -> Option<(&str, &str)> {
    error
        .downcast_ref::<zipzi_core::Status>()
        .map(|e| (e.code.as_str(), e.message.as_str()))
        .or_else(|| {
            error
                .downcast_ref::<zipzi_editor_core::PaletteMovePlanningError>()
                .map(|e| (e.code(), e.message()))
        })
        .or_else(|| {
            error
                .downcast_ref::<zipzi_editor_core::AuthoringPlanningError>()
                .map(|e| (e.code(), e.message()))
        })
}
pub(crate) fn error_code(error: &anyhow::Error) -> Option<&str> {
    failure(error).map(|(code, _)| code)
}
pub(crate) fn authoring_error(error: &anyhow::Error) -> String {
    let Some((code, message)) = failure(error) else {
        return error.to_string();
    };
    let Some(mut reason) = reason_message(code) else {
        return error.to_string();
    };
    // For these errors, only the final line is advice. Preserve all preceding
    // object and property paths, including indirect animation outputs.
    if matches!(code, "BONE_UNDER_WARP" | "REPARENT_MOTION_SPACE")
        && let Some((paths, _)) = message.rsplit_once('\n')
    {
        reason.push('\n');
        reason.push_str(paths);
    }
    reason
}
impl ActionAvailability {
    pub fn for_object(
        document: &zipzi_editor_core::Document,
        object: &ObjectRef,
        action: AuthoringAction,
    ) -> Option<Self> {
        if action == AuthoringAction::Delete
            && !matches!(object.kind, ObjectKind::Document | ObjectKind::Unresolved)
        {
            return Some(Self {
                enabled: true,
                reason: None,
            });
        }
        match document.authoring_capabilities(object) {
            Ok(capabilities) => Self::from_authoring(&capabilities, action),
            Err(error) => Some(Self {
                enabled: false,
                reason: Some(authoring_error(&error).into()),
            }),
        }
    }
    pub fn from_authoring(
        capabilities: &ObjectAuthoringCapabilities,
        action: AuthoringAction,
    ) -> Option<Self> {
        let mut value = Self::from_core(&capabilities.state(action))?;
        if value.enabled
            && action != AuthoringAction::Inspect
            && capabilities.session_reason.is_some()
        {
            value.enabled = false;
            value.reason = reason_message("AUTHORING_CANDIDATE_ACTIVE").map(Into::into);
        }
        Some(value)
    }
}
