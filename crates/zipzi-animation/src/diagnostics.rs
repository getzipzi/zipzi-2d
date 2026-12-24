//! Typed diagnostics shared by static inspection and the animation evaluator.
pub use zipzi_contract::animation::{
    AnimationIssue, AnimationIssueCode as Code, AnimationIssueScope as Scope,
};
use zipzi_core::{
    document::{ExpressionTarget, MotionClipView, MotionTrack},
    state::{DocumentState, PhysicsDisabledReason, PhysicsTargetProjection, PoseDisabledReason},
    Status,
};

use zipzi_eval::motion::diagnostics::issue;
pub(crate) fn motion_issue(
    d: &DocumentState,
    c: &MotionClipView,
    t: &MotionTrack,
) -> Option<AnimationIssue> {
    zipzi_eval::motion::diagnostics::motion_issue(
        &c.id,
        t,
        |effect| {
            d.model3_settings()
                .motion_effect_parameters(effect)
                .next()
                .is_some()
        },
        d.pose().is_some(),
        |part| d.real_parameter_for_part(part).is_some(),
    )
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
