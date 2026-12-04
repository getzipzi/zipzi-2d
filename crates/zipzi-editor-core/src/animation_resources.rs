//! Immutable resource feedback, separate from transient playback and authoring projections.
use crate::{Document, ExpressionResource, MotionResource};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};
use zipzi_animation::MotionSnapshot;
use zipzi_animation::diagnostics::{AnimationIssue, Code};

#[derive(Clone, Debug, PartialEq)]
pub enum AnimationFailure {
    MotionRemoved,
    ExpressionUnavailable,
    TriggersRemoved,
    RendererStopped,
    Runtime(zipzi_animation::AnimationError),
    Other(String),
}
impl AnimationFailure {
    pub fn from_error(error: &anyhow::Error) -> Self {
        error
            .downcast_ref::<zipzi_animation::AnimationError>()
            .map_or_else(
                || Self::Other(error.to_string()),
                |error| Self::Runtime(error.clone()),
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnimationDiagnostic {
    MissingAttachment {
        path: String,
    },
    UnresolvedMotion {
        motion: String,
        category: String,
        target: String,
    },
    UnsupportedChannel {
        motion: String,
        channel: String,
    },
    UnconfiguredMotionEffect {
        motion: String,
        group: String,
    },
    PartOpacityWithoutPose {
        motion: String,
        part: String,
    },
    UnconfiguredExpressionEntry {
        expression: String,
        entry_id: String,
    },
    UnresolvedExpression {
        expression: String,
        target: String,
    },
    UnresolvedPhysics {
        target: String,
    },
    UnconfiguredPhysicsChannel {
        channel_id: String,
    },
    UnconfiguredPoseItem {
        item_id: String,
    },
    UnresolvedPose {
        target: String,
    },
    SoundUnsupported {
        motion: String,
        file: String,
    },
    PhysicsStepLimit,
    RuntimeCoverage {
        detail: String,
    },
}

pub struct AnimationParameter {
    pub id: String,
    pub name: String,
    pub runtime_id: String,
}

pub struct AnimationCatalog {
    pub motions: Vec<MotionResource>,
    pub expressions: Vec<ExpressionResource>,
    pub parameters: Vec<AnimationParameter>,
    pub physics: bool,
    pub pose: bool,
    pub diagnostics: Vec<AnimationDiagnostic>,
    // Match SDK coverage to the same typed resource issue, so feedback is localized
    // and deduplicated. Unknown future SDK messages remain visible as details.
    static_issues: BTreeSet<AnimationIssue>,
    legacy: BTreeSet<String>,
}
impl AnimationCatalog {
    pub fn diagnostics_for(&self, snapshot: Option<&MotionSnapshot>) -> Vec<AnimationDiagnostic> {
        let mut result = self.diagnostics.clone();
        if let Some(snapshot) = snapshot {
            let mut extra = BTreeSet::new();
            let mut covered = self.legacy.clone();
            for issue in &snapshot.diagnostics {
                if let Some(message) = &issue.legacy_coverage {
                    covered.insert(message.clone());
                }
                if self.static_issues.contains(issue) {
                    continue;
                }
                extra.insert(match issue.code {
                    Code::PhysicsStepLimit => AnimationDiagnostic::PhysicsStepLimit,
                    _ => AnimationDiagnostic::RuntimeCoverage {
                        detail: issue
                            .legacy_coverage
                            .clone()
                            .unwrap_or_else(|| format!("{:?} {}", issue.code, issue.object_id)),
                    },
                });
            }
            for detail in snapshot.coverage.iter().filter(|d| !covered.contains(*d)) {
                extra.insert(if detail == "Physics: step limit reached" {
                    AnimationDiagnostic::PhysicsStepLimit
                } else {
                    AnimationDiagnostic::RuntimeCoverage {
                        detail: detail.clone(),
                    }
                });
            }
            result.extend(extra);
        }
        result
    }
    fn from_model(model: &zipzi_core::state::DocumentState) -> Self {
        let static_issues: BTreeSet<_> = zipzi_animation::diagnostics::animation_issues(model)
            .expect("validated animation resources")
            .into_iter()
            .collect();
        let legacy = static_issues
            .iter()
            .filter_map(|i| i.legacy_coverage.clone())
            .collect();
        let registrations: HashMap<_, _> = model
            .motion_groups()
            .iter()
            .flat_map(|g| {
                g.entries
                    .iter()
                    .enumerate()
                    .map(move |(n, r)| (r.id.as_str(), format!("{}[{}]", g.name, n + 1)))
            })
            .collect();
        let mut diagnostics: Vec<_> = static_issues
            .iter()
            .map(|i| {
                let motion = || {
                    model
                        .motion(&i.owner_id)
                        .map_or_else(|| i.owner_id.clone(), |m| m.name.clone())
                };
                let expression = || {
                    model
                        .expression(&i.owner_id)
                        .map_or_else(|| i.owner_id.clone(), |m| m.name.clone())
                };
                match i.code {
                    Code::MissingAttachment => AnimationDiagnostic::MissingAttachment {
                        path: i.reference.clone(),
                    },
                    Code::UnconfiguredMotion => AnimationDiagnostic::RuntimeCoverage {
                        detail: i.legacy_coverage.clone().unwrap(),
                    },
                    Code::UnresolvedMotion => AnimationDiagnostic::UnresolvedMotion {
                        motion: motion(),
                        category: i.category.clone(),
                        target: i.reference.clone(),
                    },
                    Code::UnsupportedChannel => AnimationDiagnostic::UnsupportedChannel {
                        motion: motion(),
                        channel: i.reference.clone(),
                    },
                    Code::UnconfiguredMotionEffect => {
                        AnimationDiagnostic::UnconfiguredMotionEffect {
                            motion: motion(),
                            group: i.reference.clone(),
                        }
                    }
                    Code::PartOpacityWithoutPose => AnimationDiagnostic::PartOpacityWithoutPose {
                        motion: motion(),
                        part: model
                            .part(&i.reference)
                            .map_or_else(|| i.reference.clone(), |p| p.name.clone()),
                    },
                    Code::UnconfiguredExpression => {
                        AnimationDiagnostic::UnconfiguredExpressionEntry {
                            expression: expression(),
                            entry_id: i.object_id.clone(),
                        }
                    }
                    Code::UnresolvedExpression => AnimationDiagnostic::UnresolvedExpression {
                        expression: expression(),
                        target: i.reference.clone(),
                    },
                    Code::UnconfiguredPhysics => AnimationDiagnostic::UnconfiguredPhysicsChannel {
                        channel_id: i.object_id.clone(),
                    },
                    Code::UnresolvedPhysics => AnimationDiagnostic::UnresolvedPhysics {
                        target: i.reference.clone(),
                    },
                    Code::UnconfiguredPose => AnimationDiagnostic::UnconfiguredPoseItem {
                        item_id: i.object_id.clone(),
                    },
                    Code::UnresolvedPose => AnimationDiagnostic::UnresolvedPose {
                        target: i.reference.clone(),
                    },
                    Code::SoundUnsupported => AnimationDiagnostic::SoundUnsupported {
                        motion: registrations
                            .get(i.object_id.as_str())
                            .cloned()
                            .unwrap_or_else(motion),
                        file: i.reference.clone(),
                    },
                    Code::PhysicsStepLimit => AnimationDiagnostic::PhysicsStepLimit,
                }
            })
            .collect();
        diagnostics.sort();
        Self {
            motions: Vec::new(),
            expressions: Vec::new(),
            parameters: model
                .parameter_order()
                .iter()
                .filter_map(|id| model.parameter(id))
                .map(|p| AnimationParameter {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    runtime_id: p.runtime_id.clone(),
                })
                .collect(),
            physics: model.physics().is_some(),
            pose: model.pose().is_some(),
            diagnostics,
            static_issues,
            legacy,
        }
    }
}
impl Document {
    /// Borrow resource definitions for read-only inspection without exposing the
    /// authoring model or copying motion curves on each preview frame.
    pub fn motion_groups(&self) -> Vec<zipzi_core::document::MotionGroup> {
        self.model().motion_groups().to_vec()
    }
    pub fn motion_registration(
        &self,
        id: &str,
    ) -> Option<(
        zipzi_core::document::MotionContainer,
        zipzi_core::document::MotionRegistration,
    )> {
        self.model()
            .motion_registration(id)
            .map(|(owner, value)| (owner, value.clone()))
    }
    pub fn expression_entry(
        &self,
        id: &str,
    ) -> Option<(
        zipzi_core::document::ExpressionAsset,
        zipzi_core::document::ExpressionEntry,
    )> {
        self.model()
            .expression_entry(id)
            .map(|(asset, value)| (asset.clone(), value.clone()))
    }
    pub fn motion_definition(&self, id: &str) -> Option<Arc<zipzi_core::document::MotionClip>> {
        self.model().motion(id).cloned().map(Arc::new)
    }

    /// Read the timing of the displayed clip, including pending property changes.
    pub fn motion_duration(&self, id: &str) -> Option<f32> {
        self.model().motion(id).map(|clip| clip.duration)
    }

    pub fn expression_definition(&self, id: &str) -> Option<zipzi_core::document::ExpressionAsset> {
        self.model().expression(id).cloned()
    }

    pub fn physics_definition(&self) -> Option<Arc<zipzi_core::document::PhysicsAsset>> {
        self.model().physics().clone()
    }

    pub fn pose_definition(&self) -> Option<Arc<zipzi_core::document::PoseAsset>> {
        self.model().pose().clone()
    }

    pub fn animation_catalog(&self) -> Arc<AnimationCatalog> {
        let generation = self.model_generation();
        let mut cache = self.animation_catalog.lock().unwrap();
        if let Some((revision, catalog)) = &*cache {
            if *revision == generation {
                return catalog.clone();
            }
        }
        let mut catalog = AnimationCatalog::from_model(&self.model());
        catalog.motions = self.motion_resources();
        catalog.expressions = self.expression_resources();
        let catalog = Arc::new(catalog);
        *cache = Some((generation, catalog.clone()));
        catalog
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_files_are_visible_without_starting_a_preview() {
        let mut model = zipzi_core::state::DocumentState::new(
            &uuid::Uuid::new_v4().to_string(),
            Default::default(),
        )
        .unwrap()
        .builder();
        model
            .set_missing_attachments(vec![
                "motions/missing.motion3.json".into(),
                "textures/missing.png".into(),
            ])
            .unwrap();
        let catalog = AnimationCatalog::from_model(&model.freeze().unwrap().state);
        assert_eq!(
            catalog.diagnostics_for(None),
            vec![
                AnimationDiagnostic::MissingAttachment {
                    path: "motions/missing.motion3.json".into()
                },
                AnimationDiagnostic::MissingAttachment {
                    path: "textures/missing.png".into()
                },
            ]
        );
    }
}
