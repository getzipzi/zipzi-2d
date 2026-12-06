//! UI-independent adaptation of SDK authoring results. Selection and location
//! suggestions are transient; they never activate an expression or enter history.
use super::*;
#[path = "authoring/preview.rs"]
mod preview;
use crate::{ObjectKind, ObjectRef};
pub use preview::{EditPreview, FieldCapture};
#[path = "authoring/bone_parent.rs"]
mod bone_parent;
#[path = "authoring/constraints.rs"]
mod constraints;
pub use bone_parent::{BoneReparentImpact, BoneReparentPlan};
pub use constraints::{IkControlPosition, SkeletalConstraintPlan};
#[path = "authoring/creation.rs"]
mod creation;
#[path = "authoring/scene_creation.rs"]
mod scene_creation;
pub use scene_creation::{SceneObjectCreationPlan, SceneObjectType};
#[path = "authoring/moving.rs"]
mod moving;
#[path = "authoring/stepping.rs"]
mod stepping;
pub use moving::{
    PaletteMove, PaletteMoveDestination, PaletteMovePlan, PalettePosition, PaletteProjection,
};
pub use stepping::PaletteMovePlanningError;
#[path = "authoring/animation_library.rs"]
mod animation_library;
#[path = "authoring/expression.rs"]
mod expression;
pub use animation_library::AnimationLibraryPlan;
#[path = "authoring/animation_management.rs"]
mod animation_management;
pub use animation_management::{
    AnimationDeletionPlan, AnimationRemoval, MotionCopyKind, MotionCopyPlan,
};
#[path = "authoring/publication.rs"]
mod publication;
pub(super) use publication::{keeps_hierarchy_trees, refresh_index};

/// Identifies one editor-owned gesture. Cancel/finish permanently retires it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpressionEntryEditToken(Uuid);

#[derive(Debug, Clone)]
pub struct OperationResult {
    pub receipt: zipzi_sdk::Publication,
    pub suggested_selection: Vec<ObjectRef>,
    pub locations: Vec<ObjectRef>,
}

#[derive(Debug, Clone)]
pub struct ExpressionAuthoringCapabilities {
    pub domain: zipzi_contract::authoring::ExpressionCapabilities,
    /// Editor-only conditions remain separate from SDK domain reasons.
    pub session_reason: Option<AuthoringSessionReason>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthoringSessionReason {
    CandidateActive,
}

#[path = "authoring/binding.rs"]
mod binding;
#[path = "authoring/ordinary_binding.rs"]
mod ordinary_binding;
pub use ordinary_binding::{
    OrdinaryBindingAction, OrdinaryBindingCapture, OrdinaryBindingPlan, ParameterKeyformAction,
};
#[path = "authoring/business.rs"]
mod business;
#[path = "authoring/motion.rs"]
mod motion;
#[path = "authoring/physics.rs"]
mod physics;
pub use business::{BusinessAction, BusinessDestination, BusinessPlan};
#[derive(Debug, Clone)]
pub struct PhysicsAuthoringCapabilities {
    pub domain: zipzi_contract::authoring::PhysicsCapabilities,
    pub session_reason: Option<AuthoringSessionReason>,
}

#[path = "authoring/pose.rs"]
mod pose;
pub use pose::PoseAuthoringCapabilities;

#[path = "authoring/organization.rs"]
mod organization;
pub use organization::OrganizationAuthoringCapabilities;

#[path = "authoring/scene.rs"]
mod scene;
pub use scene::SceneAuthoringCapabilities;
#[path = "authoring/deletion.rs"]
mod deletion;
pub use deletion::{
    TreeDeletionCancellation, TreeDeletionCompletion, TreeDeletionPlan, TreeDeletionTask,
};

#[path = "authoring/content.rs"]
mod content;
pub use content::SceneContentAuthoringCapabilities;

#[path = "authoring/references.rs"]
mod references;
pub use references::ReferenceAuthoringCapabilities;

#[path = "authoring/resources.rs"]
mod resources;

pub use resources::{ResourceAuthoringCapabilities, TextureInfo};

impl Document {
    pub(super) fn ensure_authoring_idle(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.gesture().is_none(),
            "Finish the active editor gesture first"
        );
        Ok(())
    }
}

impl crate::Editor {
    pub(crate) fn ensure_authoring_target(
        &self,
        id: crate::DocumentId,
        context: &str,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.active_id() == Some(id) && !self.is_busy() && !self.exiting(),
            "{context} context changed"
        );
        self.active_session().unwrap().ensure_authoring_idle()
    }
}

impl crate::DocumentSession {
    fn ensure_authoring_idle(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.animation.timeline.edit.is_none(),
            "Finish the active Timeline gesture first"
        );
        Ok(())
    }

    /// Reconcile playback and Timeline only after a successful document operation.
    fn execute_authoring(
        &mut self,
        operation: impl FnOnce(&mut Document) -> anyhow::Result<OperationResult>,
    ) -> anyhow::Result<OperationResult> {
        self.ensure_authoring_idle()?;
        self.exit_manual_mesh();
        let evaluation = self.document.evaluation_revision();
        let textures = self.document.textures.snapshot();
        let result = operation(&mut self.document)?;
        // A successful native publication can replace image pixels without
        // changing topology. Retire the host scene snapshot as well as the SDK
        // frame; subsequent viewport requests must carry the new resources.
        if (result.receipt.kind != zipzi_sdk::PublicationKind::Unchanged)
            && (self.document.evaluation_revision() != evaluation
                || result
                    .receipt
                    .writes
                    .records()
                    .iter()
                    .any(|r| r.domain == zipzi_core::state::RecordDomain::Mesh)
                || !Arc::ptr_eq(&textures, &self.document.textures.snapshot()))
        {
            self.invalidate_scene();
        }
        // Refresh tool projections even for label-only publications.
        self.modeling.tools.reconcile(&mut self.document);
        self.reconcile_animation();
        Ok(result)
    }
}

#[path = "authoring/reparenting.rs"]
mod reparenting;
pub use reparenting::{PalettePreservation, PaletteReparentCapture, PaletteReparentPlan};

#[path = "authoring/capabilities.rs"]
mod capabilities;
pub(super) use capabilities::AuthoringCapabilityCache;
pub use capabilities::{
    AuthoringAction, AuthoringCollectionCapabilities, AuthoringPlanningError, CollectionTarget,
    ObjectAuthoringCapabilities,
};

#[path = "authoring/results.rs"]
mod results;

pub use physics::PhysicsChannelAction;
