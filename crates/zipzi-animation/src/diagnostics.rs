//! Typed diagnostics shared by static inspection and the animation evaluator.
pub use zipzi_contract::animation::{
    AnimationIssue, AnimationIssueCode as Code, AnimationIssueScope as Scope,
};
use zipzi_core::{
    document::{
        supported_model_motion_channel, ExpressionTarget, MotionClip, MotionTrack,
        MotionTrackTarget, MOTION_EFFECT_GROUPS,
    },
    state::{DocumentState, PhysicsDisabledReason, PhysicsTargetProjection, PoseDisabledReason},
    Status,
};

fn issue(code: Code, owner: &str, object: &str, reference: &str) -> AnimationIssue {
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
pub(crate) fn motion_issue(
    d: &DocumentState,
    c: &MotionClip,
    t: &MotionTrack,
) -> Option<AnimationIssue> {
    let (code, value) = match &t.target {
        MotionTrackTarget::Unresolved {
            category,
            runtime_id,
        } => {
            let mut i = issue(Code::UnresolvedMotion, &c.id, &t.id, runtime_id);
            i.category = category.clone();
            return Some(i);
        }
        MotionTrackTarget::Unspecified => (Code::UnconfiguredMotion, ""),
        MotionTrackTarget::Model { runtime_id } => {
            let code = if !supported_model_motion_channel(runtime_id) {
                Code::UnsupportedChannel
            } else if MOTION_EFFECT_GROUPS.contains(&runtime_id.as_str())
                && d.model3_settings()
                    .motion_effect_parameters(runtime_id)
                    .next()
                    .is_none()
            {
                Code::UnconfiguredMotionEffect
            } else {
                return None;
            };
            (code, runtime_id.as_str())
        }
        MotionTrackTarget::Property {
            key: zipzi_core::function::PropertyKey::PartOpacity { part: part_id },
        } if d.pose().is_none() && d.real_parameter_for_part(part_id).is_none() => {
            (Code::PartOpacityWithoutPose, part_id.as_str())
        }
        _ => return None,
    };
    Some(issue(code, &c.id, &t.id, value))
}
pub(crate) fn control_error(owner: &str, error: Status) -> AnimationIssue {
    let mut i = issue(Code::ControlEvaluation, owner, owner, &error.message);
    i.category = error.code;
    i
}
pub(crate) fn physics_issue(
    owner: &str,
    id: &str,
    reason: &PhysicsDisabledReason,
) -> AnimationIssue {
    match reason {
        PhysicsDisabledReason::UnresolvedParameter { runtime_id } => {
            issue(Code::UnresolvedPhysics, owner, id, runtime_id)
        }
        _ => issue(Code::UnconfiguredPhysics, owner, id, ""),
    }
}
pub(crate) fn step_limit(owner: &str) -> AnimationIssue {
    issue(Code::PhysicsStepLimit, owner, owner, "")
}
pub(crate) fn pose_issue(owner: &str, id: &str, reason: &PoseDisabledReason) -> AnimationIssue {
    match reason {
        PoseDisabledReason::Unresolved { runtime_id } => {
            issue(Code::UnresolvedPose, owner, id, runtime_id)
        }
        _ => issue(Code::UnconfiguredPose, owner, id, ""),
    }
}
pub fn animation_issues(d: &DocumentState) -> Result<Vec<AnimationIssue>, Status> {
    let mut result = Vec::new();
    for path in d.missing_attachments() {
        result.push(issue(Code::MissingAttachment, d.id(), "", path));
    }
    for id in d.motion_order() {
        let clip = d.motion(id).unwrap();
        result.extend(clip.tracks.iter().filter_map(|t| motion_issue(d, clip, t)));
        if let Some(s) = &clip.skeletal {
            for (mesh, track) in &s.channels.sequences {
                if !matches!(d.sequence_source(mesh), Ok((source, _)) if source == mesh) {
                    let mut i = issue(Code::UnresolvedMotion, id, &track.id, mesh);
                    i.category = "Sequence".into();
                    result.push(i);
                }
            }
        }
    }
    for r in d.motion_registrations() {
        if let Some(sound) = &r.sound {
            result.push(issue(
                Code::SoundUnsupported,
                &r.clip_id,
                &r.id,
                d.attachment_path(sound).unwrap_or("missing attachment"),
            ));
        }
    }
    for id in d.expression_order() {
        for e in &d.expression(id).unwrap().entries {
            match &e.target {
                ExpressionTarget::Unspecified => {
                    result.push(issue(Code::UnconfiguredExpression, id, &e.id, ""))
                }
                ExpressionTarget::Unresolved { runtime_id } => {
                    result.push(issue(Code::UnresolvedExpression, id, &e.id, runtime_id))
                }
                _ => {}
            }
        }
    }
    if let Some(p) = d.physics() {
        for g in &p.data.settings {
            for (id, t) in g
                .inputs
                .iter()
                .map(|i| (&i.id, &i.source))
                .chain(g.outputs.iter().map(|o| (&o.id, &o.destination)))
            {
                if let Some(reason) = t.disabled_reason() {
                    result.push(physics_issue(&p.id, id, &reason));
                }
            }
        }
    }
    if let Some(p) = d.pose_projection()? {
        for item in p.disabled {
            result.push(pose_issue(
                &d.pose().as_ref().unwrap().id,
                &item.id,
                &item.reason,
            ));
        }
    }
    Ok(result)
}
