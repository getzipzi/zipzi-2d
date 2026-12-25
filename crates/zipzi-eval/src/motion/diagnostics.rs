//! Authoring and packaged playback preserve the same typed issues for
//! virtual motion targets. Disabled tracks never acquire a real write slot.
use zipzi_contract::{
    animation::{AnimationIssue, AnimationIssueCode as Code, AnimationIssueScope as Scope},
    document::{
        supported_model_motion_channel, MotionTrack, MotionTrackTarget, MOTION_EFFECT_GROUPS,
    },
};

pub fn issue(code: Code, owner: &str, object: &str, reference: &str) -> AnimationIssue {
    let scope = match code {
        Code::UnsupportedChannel
        | Code::SoundUnsupported
        | Code::PhysicsStepLimit
        | Code::ControlEvaluation => Scope::Playback,
        _ => Scope::Document,
    };
    AnimationIssue {
        code,
        scope,
        owner_id: owner.into(),
        object_id: object.into(),
        reference: reference.into(),
        category: String::new(),
    }
}
pub fn motion_issue(
    motion_id: &str,
    t: &MotionTrack,
    has_effect: impl FnOnce(&str) -> bool,
    has_pose: bool,
    has_part_parameter: impl FnOnce(&str) -> bool,
) -> Option<AnimationIssue> {
    let (code, value) = match &t.target {
        MotionTrackTarget::Unresolved {
            category,
            runtime_id,
        } => {
            let mut i = issue(Code::UnresolvedMotion, motion_id, &t.id, runtime_id);
            i.category = category.clone();
            return Some(i);
        }
        MotionTrackTarget::Unspecified => (Code::UnconfiguredMotion, ""),
        MotionTrackTarget::Model { runtime_id } => {
            let code = if !supported_model_motion_channel(runtime_id) {
                Code::UnsupportedChannel
            } else if MOTION_EFFECT_GROUPS.contains(&runtime_id.as_str()) && !has_effect(runtime_id)
            {
                Code::UnconfiguredMotionEffect
            } else {
                return None;
            };
            (code, runtime_id.as_str())
        }
        MotionTrackTarget::Property {
            key: zipzi_contract::function::PropertyKey::PartOpacity { part: part_id },
        } if !has_pose && !has_part_parameter(part_id) => {
            (Code::PartOpacityWithoutPose, part_id.as_str())
        }
        _ => return None,
    };
    Some(issue(code, motion_id, &t.id, value))
}
