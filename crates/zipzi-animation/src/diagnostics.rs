//! Typed coverage shared by static inspection and the animation evaluator.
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
        Code::UnsupportedChannel | Code::SoundUnsupported | Code::PhysicsStepLimit => {
            Scope::Playback
        }
        _ => Scope::Document,
    };
    AnimationIssue {
        code,
        scope,
        owner_id: owner.into(),
        object_id: object.into(),
        reference: reference.into(),
        category: String::new(),
        legacy_coverage: None,
    }
}
pub(crate) fn motion_issue(
    d: &DocumentState,
    c: &MotionClip,
    t: &MotionTrack,
) -> Option<AnimationIssue> {
    let (code, value, category, legacy) = match &t.target {
        MotionTrackTarget::Unresolved {
            category,
            runtime_id,
        } => (
            Code::UnresolvedMotion,
            runtime_id.as_str(),
            category.as_str(),
            format!(
                "{}: virtual {category} {runtime_id} has no drawable target",
                c.id
            ),
        ),
        MotionTrackTarget::Unspecified => (
            Code::UnconfiguredMotion,
            "",
            "",
            format!("motion {} track {} needs configuration", c.id, t.id),
        ),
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
            (
                code,
                runtime_id.as_str(),
                "",
                format!(
                    "{}: Model {runtime_id} mapping requires model3 Groups",
                    c.id
                ),
            )
        }
        MotionTrackTarget::PartOpacity { part_id } if d.pose().is_none() => (
            Code::PartOpacityWithoutPose,
            part_id.as_str(),
            "",
            format!("{}: PartOpacity {part_id} has no Pose asset", c.id),
        ),
        _ => return None,
    };
    let mut i = issue(code, &c.id, &t.id, value);
    i.category = category.into();
    i.legacy_coverage = Some(legacy);
    Some(i)
}
pub(crate) fn physics_issue(
    owner: &str,
    id: &str,
    reason: &PhysicsDisabledReason,
) -> AnimationIssue {
    let mut i = match reason {
        PhysicsDisabledReason::UnresolvedParameter { runtime_id } => {
            issue(Code::UnresolvedPhysics, owner, id, runtime_id)
        }
        _ => issue(Code::UnconfiguredPhysics, owner, id, ""),
    };
    i.legacy_coverage = Some(format!("Physics: {reason:?} channel {id}"));
    i
}
pub(crate) fn step_limit(owner: &str) -> AnimationIssue {
    let mut i = issue(Code::PhysicsStepLimit, owner, owner, "");
    i.legacy_coverage = Some("Physics: step limit reached".into());
    i
}
pub(crate) fn pose_issue(owner: &str, id: &str, reason: &PoseDisabledReason) -> AnimationIssue {
    let mut i = match reason {
        PoseDisabledReason::Unresolved { runtime_id } => {
            issue(Code::UnresolvedPose, owner, id, runtime_id)
        }
        _ => issue(Code::UnconfiguredPose, owner, id, ""),
    };
    i.legacy_coverage = Some(format!("pose item {id} is unavailable"));
    i
}
pub(crate) fn emit(
    i: AnimationIssue,
    legacy: &mut Vec<String>,
    diagnostics: &mut Vec<AnimationIssue>,
) {
    if let Some(detail) = &i.legacy_coverage {
        legacy.push(detail.clone());
    }
    diagnostics.push(i);
}
pub fn animation_issues(d: &DocumentState) -> Result<Vec<AnimationIssue>, Status> {
    let mut result = Vec::new();
    for path in d.missing_attachments() {
        result.push(issue(Code::MissingAttachment, d.id(), "", path));
    }
    for id in d.motion_order() {
        let clip = d.motion(id).unwrap();
        result.extend(clip.tracks.iter().filter_map(|t| motion_issue(d, clip, t)));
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
