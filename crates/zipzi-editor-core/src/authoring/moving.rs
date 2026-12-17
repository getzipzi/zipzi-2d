//! Stable palette destinations adapted to native collection plans. The SDK owns
//! ordering, subtree normalization, locks, cycles and atomic publication.
use super::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_contract::document::OrganizationCollection as Collection;
use zipzi_contract::document::OrganizationEdit;
use zipzi_contract::document::ReparentEdit;
use zipzi_contract::document::ReparentPlacement;
use zipzi_contract::document::ReparentStrategy;
use zipzi_contract::document::SceneCollection;
use zipzi_contract::document::SceneEdit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaletteProjection {
    Organization,
    Parameters,
    Deformation,
    Skeleton,
}

impl PaletteProjection {
    pub(crate) fn hierarchy(self) -> Option<zipzi_contract::document::HierarchyProjection> {
        use zipzi_contract::document::HierarchyProjection as H;
        match self {
            Self::Organization => Some(H::Part),
            Self::Deformation => Some(H::Deformer),
            Self::Skeleton => Some(H::Bone),
            Self::Parameters => None,
        }
    }
}

/// Lightweight destination metadata; a host plans only the chosen destination.
/// `None` denotes the projection root and has an empty, host-localized path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteMoveDestination {
    pub object: Option<ObjectRef>,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PalettePosition {
    Before,
    After,
    Inside,
}

#[derive(Clone, Debug)]
pub struct PaletteMove {
    pub projection: PaletteProjection,
    pub sources: Vec<ObjectRef>,
    /// None is the root of the source object's collection.
    pub target: Option<ObjectRef>,
    pub position: PalettePosition,
}

#[derive(Clone, Debug)]
pub struct PaletteMovePlan(pub(super) MovePlan);
#[derive(Clone, Debug)]
pub(super) enum MovePlan {
    Organization(crate::EditPreview<zipzi_core::state::OrganizationOutcome>),
    Scene(crate::EditPreview<zipzi_core::state::SceneOutcome>),
    Reparent {
        plan: crate::EditPreview<zipzi_runtime::ReparentResult>,
        preview_revision: Option<u64>,
    },
    BoneParent(crate::BoneReparentPlan),
    PaletteEdit(crate::EditPreview<()>),
}
impl PaletteMovePlan {
    pub(crate) fn source_version(&self) -> zipzi_sdk::Version {
        match &self.0 {
            MovePlan::Scene(plan) => plan.version(),
            MovePlan::Reparent { plan, .. } => plan.version(),
            MovePlan::Organization(plan) => plan.version(),
            MovePlan::BoneParent(plan) => plan.version(),
            MovePlan::PaletteEdit(plan) => plan.version(),
        }
    }
    pub fn is_noop(&self) -> bool {
        match &self.0 {
            MovePlan::Organization(plan) => plan.is_noop(),
            MovePlan::Scene(plan) => plan.is_noop(),
            MovePlan::Reparent { plan, .. } => plan.is_noop(),
            MovePlan::BoneParent(plan) => plan.is_noop(),
            MovePlan::PaletteEdit(plan) => plan.is_noop(),
        }
    }
}

impl Document {
    pub fn supports_bone_parent(&self, source: &ObjectRef) -> bool {
        let model = self.model();
        let Some(rig) = model.rig() else { return false };
        match source.kind {
            ObjectKind::Mesh => {
                if !model
                    .mesh(&source.id)
                    .is_some_and(|mesh| mesh.skinning.is_none())
                {
                    return false;
                }
                !rig.members().any(|member| {
                    member.mesh_id() == Some(source.id.as_str())
                        && (model.mesh(&source.id).is_some_and(|m|m.has_frame_positions())
                            || zipzi_core::evaluation::EvaluationModel::member_has_animated_positions(&*model, member))
                })
            }
            ObjectKind::Deformer => model.transform(&source.id).is_some_and(|t| {
                t.warp().is_some()
                    && rig
                        .bone_parts
                        .values()
                        .any(|part| part.as_str() == t.part())
            }),
            _ => false,
        }
    }
    fn sibling_projection(
        &self,
        request: &PaletteMove,
    ) -> Option<zipzi_contract::document::HierarchyProjection> {
        if request.position == PalettePosition::Inside {
            return None;
        }
        let projection = request.projection.hierarchy()?;
        let anchor = request.target.as_ref()?;
        if !request
            .sources
            .iter()
            .chain(std::iter::once(anchor))
            .all(|object| object.kind != ObjectKind::DrawOrderGroup)
        {
            // A drawing-group role can share its Part's persistent ID.
            return None;
        }
        let model = self.model();
        let layout = model.hierarchy_layout(projection);
        request
            .sources
            .iter()
            .all(|s| layout.are_siblings(&s.id, &anchor.id))
            .then_some(projection)
    }

    fn validate_move_objects(&self, request: &PaletteMove) -> Result<()> {
        ensure!(
            request.projection != PaletteProjection::Skeleton,
            "Choose siblings under the same Bone Tree parent"
        );
        for source in &request.sources {
            self.organization_authoring_capabilities(source)?;
        }
        if let Some(target) = &request.target {
            if request.projection == PaletteProjection::Deformation
                && target.kind == ObjectKind::Bone
            {
                ensure!(self.model().bone(&target.id).is_some(), "Missing bone");
                ensure!(!self.object_state(target).locked(), "Target bone is locked");
            } else {
                self.organization_authoring_capabilities(target)?;
            }
        }
        Ok(())
    }
    fn palette_deformation_reparent(&self, request: &PaletteMove) -> Result<Option<ReparentEdit>> {
        if request.projection != PaletteProjection::Deformation
            || request.sources.is_empty()
            || !request
                .sources
                .iter()
                .all(|o| matches!(o.kind, ObjectKind::Mesh | ObjectKind::Deformer))
        {
            return Ok(None);
        }
        super::reparenting::reparent_edit(
            &self.model(),
            request,
            self.preservation_context(),
            crate::PalettePreservation::ParameterDomain,
        )
        .map(Some)
    }

    /// Tree hover checks structural support without converting every keyform.
    /// The complete numeric conversion is planned once when the move is applied.
    /// Deformer subtrees that cannot preserve their shape are rejected here too.
    pub fn palette_deformation_move_support(
        &self,
        request: &PaletteMove,
    ) -> Result<Option<zipzi_core::document::ReparentSupport>> {
        if request.projection != PaletteProjection::Deformation
            || self.sibling_projection(request).is_some()
        {
            return Ok(None);
        }
        let Some(edit) = self.palette_deformation_reparent(request)? else {
            return Ok(None);
        };
        self.ensure_authoring_idle()?;
        self.validate_move_objects(request)?;
        Ok(Some(self.session.reparent_support(&edit)?))
    }

    pub fn palette_move_destinations(
        &self,
        projection: PaletteProjection,
    ) -> Result<Vec<PaletteMoveDestination>> {
        if projection == PaletteProjection::Skeleton {
            return Ok(Vec::new());
        }
        if projection == PaletteProjection::Deformation {
            return Ok(self.deformation_move_destinations());
        }
        let index = self.object_index();
        let kind = if projection == PaletteProjection::Organization {
            ObjectKind::Part
        } else {
            ObjectKind::ParameterGroup
        };
        let mut result = Vec::new();
        let mut pending: Vec<(Option<ObjectRef>, String)> = vec![(None, String::new())];
        let mut seen = std::collections::HashSet::new();
        while let Some((object, path)) = pending.pop() {
            let owner = object.as_ref().map(|object| object.id.clone());
            let collection = if projection == PaletteProjection::Organization {
                Collection::PartMembers { part_id: owner }
            } else {
                Collection::ParameterGroups { parent_id: owner }
            };
            result.push(PaletteMoveDestination {
                object: object.clone(),
                path: path.clone(),
            });
            let mut children = Vec::new();
            let handles = self.model().organization_collection(&collection)?;
            for handle in handles {
                if (kind == ObjectKind::Part && self.model().part(&handle).is_none())
                    || !seen.insert(handle.clone())
                {
                    continue;
                }
                let object = ObjectRef::new(kind, &handle);
                let name = index.name(&object);
                let child_path = if path.is_empty() {
                    name.to_owned()
                } else {
                    format!("{path} / {name}")
                };
                children.push((Some(object), child_path));
            }
            // Preorder in native sibling order, without recursion or cloning
            // the scene tree and its non-container objects.
            pending.extend(children.into_iter().rev());
        }
        Ok(result)
    }

    fn deformation_move_destinations(&self) -> Vec<PaletteMoveDestination> {
        let index = self.object_index();
        let model = self.model();
        let mut children = std::collections::HashMap::<&str, Vec<&str>>::new();
        let mut seen = std::collections::HashSet::new();
        // Match SceneCollection::Deformation's native sibling order, but group
        // every parent in one pass instead of rescanning the scene per deformer.
        for id in model
            .hierarchy_order()
            .deformation
            .iter()
            .chain(model.transform_order())
        {
            if let Some(transform) = model.transform(id).filter(|_| seen.insert(id.as_str())) {
                children.entry(transform.parent()).or_default().push(id);
            }
        }
        for id in model.bone_order() {
            let bone = model.bone(id).expect("ordered bone");
            children
                .entry(bone.parent_id.as_deref().unwrap_or(""))
                .or_default()
                .push(id);
        }
        let reference = |id: &str| {
            ObjectRef::new(
                if model.bone(id).is_some() {
                    ObjectKind::Bone
                } else {
                    ObjectKind::Deformer
                },
                id,
            )
        };
        let mut result = Vec::with_capacity(seen.len() + model.bone_order().len() + 1);
        let mut pending = vec![("", String::new())];
        seen.clear();
        while let Some((id, path)) = pending.pop() {
            let object = (!id.is_empty()).then(|| reference(id));
            result.push(PaletteMoveDestination {
                object,
                path: path.clone(),
            });
            for &child in children.get(id).into_iter().flatten().rev() {
                if !seen.insert(child) {
                    continue;
                }
                let object = reference(child);
                let name = index.name(&object);
                let child_path = if path.is_empty() {
                    name.to_owned()
                } else {
                    format!("{path} / {name}")
                };
                pending.push((child, child_path));
            }
        }
        result
    }

    pub fn plan_palette_move(&self, request: PaletteMove) -> Result<PaletteMovePlan> {
        self.ensure_authoring_idle()?;
        let first = request
            .sources
            .first()
            .ok_or_else(|| anyhow!("Select an object first"))?;
        if let Some(projection) = self.sibling_projection(&request) {
            let anchor = request.target.as_ref().unwrap();
            let index = self.object_index();
            ensure!(
                index.get(anchor).is_some()
                    && request.sources.iter().all(|s| index.get(s).is_some()),
                "Source identity changed"
            );
            let ids: Vec<_> = request.sources.iter().map(|s| s.id.clone()).collect();
            let anchor = anchor.id.clone();
            let preview =
                EditPreview::prepare(&self.session, "Reorder siblings", None, |commands| {
                    commands.reorder_siblings(
                        projection,
                        &ids,
                        &anchor,
                        request.position == PalettePosition::After,
                    )
                })?;
            return Ok(PaletteMovePlan(MovePlan::PaletteEdit(preview)));
        }
        if request.position == PalettePosition::Inside
            && request.projection.hierarchy().is_some()
            && matches!(request.sources.as_slice(), [bone] if bone.kind == ObjectKind::Bone)
        {
            let model = self.model();
            let current = model
                .bone_record(&first.id)
                .ok_or_else(|| anyhow!("Missing bone"))?;
            let (part, target) = match (&request.target, request.projection) {
                (Some(part), PaletteProjection::Organization) if part.kind == ObjectKind::Part => {
                    let parent = current
                        .bone
                        .parent_id
                        .as_ref()
                        .filter(|_| part.id == current.part_id.as_str())
                        .map(|id| ObjectRef::new(ObjectKind::Bone, id));
                    (part.id.as_str(), parent)
                }
                (Some(bone), _) if bone.kind == ObjectKind::Bone => {
                    let target = model
                        .bone_record(&bone.id)
                        .ok_or_else(|| anyhow!("Missing bone"))?;
                    (target.part_id.as_str(), Some(bone.clone()))
                }
                (None, PaletteProjection::Skeleton | PaletteProjection::Deformation) => {
                    (current.part_id.as_str(), None)
                }
                _ => anyhow::bail!("Choose a Part, bone or the model root"),
            };
            if current.part_id.as_str() != part {
                let preview =
                    EditPreview::prepare(&self.session, "Move bone subtree", None, |commands| {
                        commands.move_bone_subtree(
                            &first.id,
                            part.to_owned().into(),
                            target.map(|o| o.id),
                        )
                    })?;
                return Ok(PaletteMovePlan(MovePlan::PaletteEdit(preview)));
            }
            return Ok(PaletteMovePlan(MovePlan::BoneParent(
                self.plan_bone_reparent(first.clone(), target)?,
            )));
        }
        self.validate_move_objects(&request)?;
        let ids: Vec<_> = request
            .sources
            .iter()
            .map(|object| object.id.clone())
            .collect();
        if request.projection == PaletteProjection::Deformation {
            ensure!(
                request
                    .sources
                    .iter()
                    .all(|object| matches!(object.kind, ObjectKind::Mesh | ObjectKind::Deformer)),
                "Select meshes or deformers"
            );
            let (collection, before) =
                super::reparenting::deformation_destination(&self.model(), &request)?;
            let SceneCollection::Deformation { ref parent_id } = collection else {
                unreachable!()
            };
            if request.sources.iter().any(|object| {
                self.model().scene_deformer_parent(&object.id)
                    != Some(parent_id.as_deref().unwrap_or(""))
            }) {
                // Moving a Mesh or a whole Deformer changes its coordinate space.
                // An unsupported subtree must not bypass conversion by falling
                // back to unchanged local coordinates.
                let mut edit = self
                    .palette_deformation_reparent(&request)?
                    .ok_or_else(|| anyhow!("Select meshes or deformers"))?;
                edit.placement = Some(ReparentPlacement { before });
                let preview_revision = (edit.strategy == ReparentStrategy::PreserveEditState)
                    .then(|| self.preview_revision());
                let source = self.session.capture_authoring();
                let plan = super::reparenting::plan_reparent_preview(
                    &source,
                    edit,
                    Default::default(),
                    &Default::default(),
                )?;
                return Ok(PaletteMovePlan(MovePlan::Reparent {
                    plan,
                    preview_revision,
                }));
            }
            return Ok(PaletteMovePlan(MovePlan::Scene(
                self.plan_scene_authoring(SceneEdit::Move {
                    ids,
                    destination: collection,
                    before,
                })?,
            )));
        }
        let collection = match request.projection {
            PaletteProjection::Parameters => {
                ensure!(
                    request
                        .sources
                        .iter()
                        .all(|object| object.kind == first.kind),
                    "Select members of one parameter collection"
                );
                let owner = match (&request.target, request.position) {
                    (Some(target), PalettePosition::Inside) => {
                        ensure!(
                            target.kind == ObjectKind::ParameterGroup,
                            "Target does not contain parameters or folders"
                        );
                        Some(target.id.clone())
                    }
                    (Some(target), _) => {
                        ensure!(
                            target.kind == first.kind,
                            "Folders and parameters have separate orders"
                        );
                        self.model()
                            .organization_owner(&target.id)
                            .map(str::to_owned)
                    }
                    (None, _) => None,
                };
                match first.kind {
                    ObjectKind::Parameter => Collection::Parameters { group_id: owner },
                    ObjectKind::ParameterGroup => Collection::ParameterGroups { parent_id: owner },
                    _ => anyhow::bail!("Expected a parameter or folder"),
                }
            }
            PaletteProjection::Organization => {
                ensure!(
                    request.sources.iter().all(|object| matches!(
                        object.kind,
                        ObjectKind::Part
                            | ObjectKind::Mesh
                            | ObjectKind::Deformer
                            | ObjectKind::Offscreen
                    )),
                    "Expected organization members"
                );
                let part_id = match (&request.target, request.position) {
                    (Some(target), PalettePosition::Inside) => {
                        ensure!(target.kind == ObjectKind::Part, "Target is not a Part");
                        Some(target.id.clone())
                    }
                    (Some(target), _) => self
                        .model()
                        .organization_owner(&target.id)
                        .map(str::to_owned),
                    (None, _) => None,
                };
                Collection::PartMembers { part_id }
            }
            PaletteProjection::Deformation | PaletteProjection::Skeleton => unreachable!(),
        };
        let before = if let Some(target) = &request.target {
            if request.position == PalettePosition::Inside {
                None
            } else {
                let mut members: Vec<_> = self
                    .model()
                    .organization_collection(&collection)?
                    .into_iter()
                    .map(|handle| handle.clone())
                    .collect();
                if matches!(collection, Collection::PartMembers { part_id: None }) {
                    members.retain(|id| {
                        self.model().part(id).is_some() == (target.kind == ObjectKind::Part)
                    });
                }
                insertion(&members, &ids, target, request.position)?
            }
        } else {
            None
        };
        Ok(PaletteMovePlan(MovePlan::Organization(
            self.plan_organization_authoring(OrganizationEdit::Move {
                ids,
                destination: collection,
                before,
            })?,
        )))
    }

    pub fn execute_palette_move(&mut self, plan: &PaletteMovePlan) -> Result<OperationResult> {
        match &plan.0 {
            MovePlan::Organization(plan) => self.execute_organization_authoring(plan),
            MovePlan::Scene(plan) => self.execute_scene_authoring(plan),
            MovePlan::Reparent {
                plan,
                preview_revision,
            } => {
                ensure!(
                    preview_revision.is_none_or(|revision| revision == self.preview_revision()),
                    AuthoringPlanningError::new("STALE_PLAN")
                );
                self.execute_scene_preview(plan)
            }
            MovePlan::BoneParent(plan) => self.execute_bone_reparent(plan),
            MovePlan::PaletteEdit(plan) => self.execute_palette_edit(plan),
        }
    }

    /// Resolve a keyboard/menu step against the full native collection, even if
    /// siblings are currently hidden by a filter or a collapsed ancestor.
    pub fn plan_palette_step(
        &self,
        projection: PaletteProjection,
        object: ObjectRef,
        down: bool,
    ) -> Result<PaletteMovePlan> {
        self.plan_palette_steps(projection, std::slice::from_ref(&object), down)
    }
}

pub(super) fn insertion(
    members: &[String],
    sources: &[String],
    target: &ObjectRef,
    position: PalettePosition,
) -> Result<Option<String>> {
    if position == PalettePosition::Before || sources.contains(&target.id) {
        return Ok(Some(target.id.clone()));
    }
    let at = members
        .iter()
        .position(|id| id == &target.id)
        .ok_or_else(|| anyhow!("Target no longer exists"))?;
    Ok(members[at + 1..]
        .iter()
        .find(|id| !sources.contains(id))
        .cloned())
}

impl crate::Editor {
    pub fn execute_palette_move(
        &mut self,
        document: crate::DocumentId,
        plan: &PaletteMovePlan,
    ) -> Result<OperationResult> {
        self.ensure_authoring_target(document, "Palette move")?;
        anyhow::ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling),
            "Modeling context changed"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| document.execute_palette_move(plan))
    }
}
