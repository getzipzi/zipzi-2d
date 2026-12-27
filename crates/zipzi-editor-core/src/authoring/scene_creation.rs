//! Scene creation defaults and independent organization/deformation positions.
//! The SDK validates owners, locks and object data and publishes one transaction.
use super::moving::PaletteProjection;
use super::*;
use zipzi_contract::document::OrganizationCollection;
use zipzi_contract::document::OrganizationEdit;
use zipzi_contract::document::SceneCollection;
use zipzi_contract::document::SceneCreate;
use zipzi_contract::document::SceneEdit;
use zipzi_contract::kernel_commands::ObjectAddress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneObjectType {
    Part,
    Mesh,
    Warp,
    Bone,
    Slot,
    Skin,
    Placeholder,
    Offscreen,
}
impl SceneObjectType {
    pub fn object_kind(self) -> ObjectKind {
        match self {
            Self::Bone => ObjectKind::Bone,
            Self::Slot => ObjectKind::Slot,
            Self::Skin => ObjectKind::Skin,
            Self::Placeholder => ObjectKind::Placeholder,
            Self::Part => ObjectKind::Part,
            Self::Mesh => ObjectKind::Mesh,
            Self::Warp => ObjectKind::Deformer,
            Self::Offscreen => ObjectKind::Offscreen,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SceneObjectCreationPlan {
    projection: PaletteProjection,
    plan: CreationPlan,
}
impl SceneObjectCreationPlan {
    pub fn projection(&self) -> PaletteProjection {
        self.projection
    }
}
#[derive(Clone, Debug)]
enum CreationPlan {
    Object(crate::EditPreview<ObjectRef>),
    Organization(crate::EditPreview<zipzi_core::state::OrganizationOutcome>),
    Scene(crate::EditPreview<zipzi_core::state::SceneOutcome>),
}

fn selected_warp(kind: SceneObjectType, selection: &[ObjectRef]) -> Option<&str> {
    match selection {
        [o] if kind == SceneObjectType::Bone && o.kind == ObjectKind::Deformer => Some(&o.id),
        _ => None,
    }
}

/// A Warp shown on a Bone Tree path supplies the same space and UV
/// placement as the corresponding row in the deformation hierarchy.
fn creation_projection(
    projection: PaletteProjection,
    kind: SceneObjectType,
    selection: &[ObjectRef],
) -> PaletteProjection {
    if projection == PaletteProjection::Skeleton && selected_warp(kind, selection).is_some() {
        PaletteProjection::Deformation
    } else {
        projection
    }
}

impl Document {
    /// Lightweight menu availability. Query native destination locks and
    /// Offscreen validation without allocating identities or building plans.
    /// Candidates are settled by the host before the final creation planner.
    pub fn validate_scene_object_creation_context(
        &self,
        kind: SceneObjectType,
        selection: &[ObjectRef],
    ) -> anyhow::Result<()> {
        self.validate_scene_object_creation_in(
            self.default_creation_projection(kind, selection),
            kind,
            selection,
        )
    }

    pub fn validate_scene_object_creation_in(
        &self,
        projection: PaletteProjection,
        kind: SceneObjectType,
        selection: &[ObjectRef],
    ) -> anyhow::Result<()> {
        let host = self.runtime_host();
        if host
            .read()
            .saving_job(host.client_id(), self.runtime_session_id())?
            .is_some()
        {
            return Err(
                zipzi_core::Status::error("PROJECT_BUSY", "A project save is outstanding").into(),
            );
        }
        if matches!(
            kind,
            SceneObjectType::Slot | SceneObjectType::Skin | SceneObjectType::Placeholder
        ) {
            self.rig_creation_owner(projection, kind, selection)?;
            return Ok(());
        }
        let projection = creation_projection(projection, kind, selection);
        if kind == SceneObjectType::Bone
            && (projection == PaletteProjection::Skeleton
                || (projection == PaletteProjection::Organization
                    && selected_warp(kind, selection).is_none()
                    && selection.len() <= 1))
        {
            self.bone_placement(projection, selection)?;
            return Ok(());
        }
        if kind == SceneObjectType::Mesh
            && let Some(under) = self.mesh_creation_target(projection, selection)
        {
            let model = self.model();
            // An unassigned fallback skin requires an explicit choice at invocation.
            if under.kind == zipzi_contract::authoring::ObjectKind::Slot
                && model.skin_settings().default_skin_id.is_none()
                && !model.skin_order().is_empty()
            {
                for skin in model.skin_order() {
                    if model.mesh_creation_parents(&under, Some(skin)).is_ok() {
                        return Ok(());
                    }
                }
                model.mesh_creation_parents(&under, Some(&model.skin_order()[0]))?;
            } else {
                model.mesh_creation_parents(&under, None)?;
            }
            return Ok(());
        }
        anyhow::ensure!(
            projection != PaletteProjection::Skeleton,
            AuthoringPlanningError::new("SELECT_MESH_BONE_OR_SLOT")
        );
        if kind == SceneObjectType::Warp
            || (kind == SceneObjectType::Bone && selected_warp(kind, selection).is_none())
        {
            self.ensure_editable(&self.deformer_creation_members(selection)?)?;
        }
        let (part_id, parent_id) = match projection {
            PaletteProjection::Organization => (
                self.scene_creation_container(selection)?.0,
                selected_warp(kind, selection).map(str::to_owned),
            ),
            PaletteProjection::Deformation => {
                anyhow::ensure!(
                    matches!(
                        kind,
                        SceneObjectType::Mesh | SceneObjectType::Warp | SceneObjectType::Bone
                    ),
                    AuthoringPlanningError::new("NO_DEFORMATION_COLLECTION")
                );
                let (part, parent, _) = self.deformation_creation_container(kind, selection)?;
                (part, parent)
            }
            PaletteProjection::Skeleton | PaletteProjection::Parameters => {
                anyhow::bail!(AuthoringPlanningError::new("NO_SCENE_COLLECTION"))
            }
        };
        let state = self
            .model()
            .collection_capabilities(&CollectionTarget::Organization(
                OrganizationCollection::PartMembers {
                    part_id: part_id.clone(),
                },
            ))?
            .create;
        if let zipzi_contract::authoring::CapabilityState::Unavailable { code }
        | zipzi_contract::authoring::CapabilityState::Unsupported { code } = state
        {
            anyhow::bail!(AuthoringPlanningError::new(code));
        }
        if projection == PaletteProjection::Deformation || parent_id.is_some() {
            let state = self
                .model()
                .collection_capabilities(&CollectionTarget::Scene(SceneCollection::Deformation {
                    parent_id,
                }))?
                .create;
            if let zipzi_contract::authoring::CapabilityState::Unavailable { code }
            | zipzi_contract::authoring::CapabilityState::Unsupported { code } = state
            {
                anyhow::bail!(AuthoringPlanningError::new(code));
            }
        }
        if kind == SceneObjectType::Offscreen {
            let part_id = part_id.ok_or_else(|| {
                anyhow::anyhow!(AuthoringPlanningError::new("OFFSCREEN_REQUIRES_PART"))
            })?;
            // The document UUID cannot be another scene object's identity.
            // Validation uses native defaults, as the final SceneCreate does.
            let status = self.model().validate_offscreen(&zipzi_core::Offscreen {
                id: self.model().id().to_owned(),
                part_id,
                ..Default::default()
            });
            if !status.is_ok() {
                return Err(AuthoringPlanningError::from_status(status).into());
            }
        }
        Ok(())
    }

    /// Capture organization placement. New deformers also wrap the selected
    /// deformation roots while keeping existing organization ownership intact.
    pub fn plan_scene_object_creation(
        &self,
        kind: SceneObjectType,
        name: String,
        selection: &[ObjectRef],
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        self.plan_scene_object_creation_in(
            self.default_creation_projection(kind, selection),
            kind,
            name,
            selection,
        )
    }

    pub fn plan_scene_object_creation_in(
        &self,
        projection: PaletteProjection,
        kind: SceneObjectType,
        name: String,
        selection: &[ObjectRef],
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        self.plan_scene_object_creation_at(projection, kind, name, selection, None)
    }

    fn plan_scene_object_creation_at(
        &self,
        projection: PaletteProjection,
        kind: SceneObjectType,
        name: String,
        selection: &[ObjectRef],
        empty_origin: Option<crate::ModelPoint>,
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        self.ensure_authoring_idle()?;
        anyhow::ensure!(
            projection != PaletteProjection::Parameters,
            AuthoringPlanningError::new("NO_SCENE_COLLECTION")
        );
        if matches!(
            kind,
            SceneObjectType::Slot | SceneObjectType::Skin | SceneObjectType::Placeholder
        ) {
            let owner = self.rig_creation_owner(projection, kind, selection)?;
            let id = Uuid::new_v4().to_string();
            let object = ObjectRef::new(kind.object_kind(), &id);
            let (label, edit) = match kind {
                SceneObjectType::Slot => (
                    "Create slot",
                    zipzi_sdk::RigEdit::single_slot(id, owner, name, Uuid::new_v4().to_string()),
                ),
                SceneObjectType::Placeholder => (
                    "Create placeholder",
                    zipzi_sdk::RigEdit::CreatePlaceholder {
                        id,
                        slot: owner,
                        name,
                    },
                ),
                SceneObjectType::Skin => {
                    ("Create skin", zipzi_sdk::RigEdit::CreateSkin { id, name })
                }
                _ => unreachable!(),
            };
            let plan = crate::EditPreview::prepare(&self.session, label, None, move |cmd| {
                cmd.edit_rig(edit)?;
                Ok(object)
            })?;
            return Ok(SceneObjectCreationPlan {
                projection,
                plan: CreationPlan::Object(plan),
            });
        }
        let projection = creation_projection(projection, kind, selection);
        if kind == SceneObjectType::Bone
            && (projection == PaletteProjection::Skeleton
                || (projection == PaletteProjection::Organization
                    && selected_warp(kind, selection).is_none()
                    && selection.len() <= 1))
        {
            return self.plan_bone_creation(projection, name, selection, empty_origin, None, &[]);
        }
        if kind == SceneObjectType::Mesh
            && let Some(under) = self.mesh_creation_target(projection, selection)
        {
            return self.plan_targeted_mesh(projection, under, name, None);
        }
        anyhow::ensure!(
            projection != PaletteProjection::Skeleton,
            AuthoringPlanningError::new("SELECT_MESH_BONE_OR_SLOT")
        );
        if projection == PaletteProjection::Deformation {
            anyhow::ensure!(
                selection.iter().all(|o| matches!(
                    o.kind,
                    ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Bone
                )),
                AuthoringPlanningError::new("EXPECTED_DEFORMATION_MEMBERS")
            );
        }
        if kind == SceneObjectType::Warp
            || (kind == SceneObjectType::Bone && selected_warp(kind, selection).is_none())
        {
            let members = self.deformer_creation_members(selection)?;
            if !members.is_empty() {
                self.ensure_editable(&members)?;
                let (part_id, before) = self.scene_creation_location(kind, selection)?;
                let name = self.scene_creation_name(name, part_id.as_deref())?;
                let create = SceneEdit::Create {
                    id: Uuid::new_v4().to_string(),
                    name,
                    object: if kind == SceneObjectType::Warp {
                        SceneCreate::Warp { bounds: None }
                    } else {
                        SceneCreate::Bone { origin: None }
                    },
                    part_id,
                    parent_id: None,
                    before,
                    deformation_before: None,
                };
                let source = self.session.capture_authoring();
                let limits = zipzi_core::state::ConversionLimits::default();
                let plan = crate::EditPreview::convert(
                    &source,
                    "Create deformer group",
                    limits,
                    &Default::default(),
                    move |commands, control| {
                        commands.group_deformer(
                            create,
                            members.into_iter().map(|object| object.id).collect(),
                            limits,
                            control,
                        )
                    },
                )?;
                return Ok(SceneObjectCreationPlan {
                    projection,
                    plan: CreationPlan::Scene(plan),
                });
            }
        }
        let (part_id, parent_id, before, deformation_before) = match projection {
            PaletteProjection::Organization => {
                let (part, before) = self.scene_creation_location(kind, selection)?;
                (
                    part,
                    selected_warp(kind, selection).map(str::to_owned),
                    before,
                    None,
                )
            }
            PaletteProjection::Deformation => {
                anyhow::ensure!(
                    matches!(
                        kind,
                        SceneObjectType::Mesh | SceneObjectType::Warp | SceneObjectType::Bone
                    ),
                    AuthoringPlanningError::new("NO_DEFORMATION_COLLECTION")
                );
                let (part, parent, after) = self.deformation_creation_container(kind, selection)?;
                let before = if after {
                    let members = self
                        .model()
                        .scene_collection(&SceneCollection::Deformation {
                            parent_id: parent.clone(),
                        })?;
                    let members: Vec<_> = members
                        .iter()
                        .filter(|object| {
                            parent.is_some()
                                || (self.model().transform(object).is_some()
                                    || self.model().bone(object).is_some())
                                    == (kind != SceneObjectType::Mesh)
                        })
                        .collect();
                    let selected: std::collections::HashSet<_> =
                        selection.iter().map(|object| object.id.as_str()).collect();
                    members
                        .iter()
                        .rposition(|object| selected.contains(object.as_str()))
                        .and_then(|i| members.get(i + 1))
                        .map(|object| object.to_string())
                } else {
                    None
                };
                (part, parent, None, before)
            }
            PaletteProjection::Skeleton | PaletteProjection::Parameters => {
                anyhow::bail!(AuthoringPlanningError::new("NO_SCENE_COLLECTION"))
            }
        };
        let name = self.scene_creation_name(name, part_id.as_deref())?;
        let id = Uuid::new_v4().to_string();
        Ok(SceneObjectCreationPlan {
            projection,
            plan: if kind == SceneObjectType::Part {
                CreationPlan::Organization(self.plan_organization_authoring(
                    OrganizationEdit::CreatePart {
                        part: zipzi_core::Part {
                            id,
                            name,
                            parent_id: part_id.unwrap_or_default(),
                            ..Default::default()
                        },
                        before,
                    },
                )?)
            } else {
                CreationPlan::Scene(self.plan_scene_authoring(SceneEdit::Create {
                    id,
                    name,
                    object: match kind {
                        SceneObjectType::Mesh => SceneCreate::Mesh {
                            texture: Default::default(),
                        },
                        SceneObjectType::Warp => SceneCreate::Warp { bounds: None },
                        SceneObjectType::Bone => SceneCreate::Bone {
                            origin: if let Some(center) = empty_origin {
                                let point = [f64::from(center.x), f64::from(center.y)];
                                let [x, y] = if let Some(parent) = parent_id.as_deref() {
                                    let space = zipzi_core::evaluation::MeshParentSpace::new(
                                        &*self.model(),
                                        parent,
                                        &self.preservation_context().parameter_values,
                                    )?;
                                    space.local_pivot(point, [0.5; 2])?
                                } else {
                                    point
                                };
                                Some(zipzi_core::PreciseVec2::new(x, y))
                            } else {
                                None
                            },
                        },
                        SceneObjectType::Offscreen => SceneCreate::Offscreen,
                        SceneObjectType::Part
                        | SceneObjectType::Slot
                        | SceneObjectType::Skin
                        | SceneObjectType::Placeholder => unreachable!(),
                    },
                    part_id,
                    parent_id,
                    before,
                    deformation_before,
                })?)
            },
        })
    }

    fn default_creation_projection(
        &self,
        kind: SceneObjectType,
        selection: &[ObjectRef],
    ) -> PaletteProjection {
        if selected_warp(kind, selection).is_some() {
            return PaletteProjection::Deformation;
        }
        if matches!(
            kind,
            SceneObjectType::Bone | SceneObjectType::Slot | SceneObjectType::Placeholder
        ) || (kind == SceneObjectType::Mesh
            && self
                .mesh_creation_target(PaletteProjection::Skeleton, selection)
                .is_some())
        {
            PaletteProjection::Skeleton
        } else {
            PaletteProjection::Organization
        }
    }

    pub fn mesh_creation_target(
        &self,
        projection: PaletteProjection,
        selection: &[ObjectRef],
    ) -> Option<ObjectAddress> {
        let [object] = selection else { return None };
        let target = match (projection, object.kind) {
            (PaletteProjection::Organization, ObjectKind::Part)
            | (PaletteProjection::Skeleton, ObjectKind::Slot | ObjectKind::Bone)
            | (PaletteProjection::Deformation, ObjectKind::Bone) => object.clone(),
            (PaletteProjection::Organization, ObjectKind::Bone) => ObjectRef::new(
                ObjectKind::Part,
                self.model()
                    .bone_record(&object.id)?
                    .part_id
                    .as_ref()?
                    .as_str(),
            ),
            (PaletteProjection::Skeleton, ObjectKind::Mesh) => {
                let model = self.model();
                if let Some(attachment) = model.slot_for_mesh(&object.id) {
                    ObjectRef::new(ObjectKind::Slot, &attachment.id)
                } else if let Some(zipzi_core::SpaceParentId::Bone(bone)) =
                    model.mesh(&object.id)?.parent_id.as_ref()
                {
                    ObjectRef::new(ObjectKind::Bone, bone.as_str())
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        Some(ObjectAddress {
            kind: target.kind.sdk_kind()?,
            id: target.id,
        })
    }

    pub fn plan_targeted_mesh(
        &self,
        projection: PaletteProjection,
        under: ObjectAddress,
        name: String,
        skin: Option<String>,
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        self.ensure_authoring_idle()?;
        let model = self.model();
        let (part, _) = model.mesh_creation_parents(&under, skin.as_deref())?;
        let name = self.scene_creation_name(name, Some(part))?;
        let plan = crate::EditPreview::prepare(&self.session, "Create mesh", None, move |cmd| {
            let spec = zipzi_sdk::MeshCreateSpec {
                id: None,
                name,
                texture_asset_id: String::new(),
                geometry: zipzi_sdk::MeshGeometry::default(),
            };
            let id = cmd.create_mesh_under(&under, spec, skin.as_deref())?;
            Ok(ObjectRef::new(ObjectKind::Mesh, id))
        })?;
        Ok(SceneObjectCreationPlan {
            projection,
            plan: CreationPlan::Object(plan),
        })
    }

    fn rig_creation_owner(
        &self,
        projection: PaletteProjection,
        kind: SceneObjectType,
        selection: &[ObjectRef],
    ) -> anyhow::Result<String> {
        anyhow::ensure!(
            projection
                == if kind == SceneObjectType::Skin {
                    PaletteProjection::Organization
                } else {
                    PaletteProjection::Skeleton
                },
            AuthoringPlanningError::new("NO_SCENE_COLLECTION")
        );
        let model = self.model();
        match (kind, selection) {
            (SceneObjectType::Slot, [o])
                if o.kind == ObjectKind::Bone && model.bone(&o.id).is_some() =>
            {
                self.ensure_editable(selection)?;
                model.require_solver_bone(&o.id, &o.id)?;
                Ok(o.id.clone())
            }
            (SceneObjectType::Placeholder, [o])
                if o.kind == ObjectKind::Slot && model.slot(&o.id).is_some() =>
            {
                self.ensure_editable(selection)?;
                Ok(o.id.clone())
            }
            (SceneObjectType::Skin, _) => Ok(String::new()),
            (SceneObjectType::Slot, _) => {
                anyhow::bail!(AuthoringPlanningError::new("SELECT_SLOT_BONE"))
            }
            _ => anyhow::bail!(AuthoringPlanningError::new("SELECT_PLACEHOLDER_SLOT")),
        }
    }

    fn plan_bone_creation(
        &self,
        projection: PaletteProjection,
        name: String,
        selection: &[ObjectRef],
        empty_origin: Option<crate::ModelPoint>,
        endpoints: Option<([[f64; 2]; 2], Option<zipzi_core::skeleton::BoneWorld>)>,
        meshes: &[ObjectRef],
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Object name is required");
        let (part, parent) = self.bone_placement(projection, selection)?;
        let model = self.model();
        let display_name = model.rig().map_or_else(
            || name.to_owned(),
            |rig| {
                let names: std::collections::HashSet<_> =
                    rig.bones.iter().map(|b| b.name.as_str()).collect();
                unique_name(name, |candidate| names.contains(candidate))
            },
        );
        let origin = empty_origin.unwrap_or_default();
        let setup = match &parent {
            Some((_, length)) => zipzi_core::skeleton::BoneLocal {
                x: f64::from(*length),
                ..Default::default()
            },
            None => zipzi_core::skeleton::BoneLocal {
                x: origin.x.into(),
                y: origin.y.into(),
                ..Default::default()
            },
        };
        let id = Uuid::new_v4().to_string();
        let bone = zipzi_core::skeleton::Bone {
            runtime_id: id.clone(),
            id,
            name: display_name,
            parent_id: (parent.map(|(id, _)| id)).map(zipzi_core::SpaceParentId::Bone),
            length: zipzi_core::skeleton::Bone::DEFAULT_CREATION_LENGTH,
            surface_anchor: None,
            motion_space: None,
            inherit: Default::default(),
            setup,
            ..Default::default()
        };
        self.ensure_editable(meshes)?;
        let segment = endpoints.map(|(endpoints, world)| {
            (
                zipzi_contract::kernel_commands::BoneSegmentSpec {
                    id: bone.id.clone(),
                    name: bone.name.clone(),
                    parent: bone.parent_id.clone(),
                    endpoints,
                    context: self.preservation_context(),
                    meshes: meshes.iter().map(|m| m.id.clone()).collect(),
                },
                world,
            )
        });
        let preview =
            crate::EditPreview::prepare(&self.session, "Create bone", None, move |commands| {
                let part_id = if let Some(id) = part {
                    id
                } else {
                    let id = Uuid::new_v4().to_string();
                    commands.edit_organization(OrganizationEdit::CreatePart {
                        part: zipzi_core::Part {
                            id: id.clone(),
                            name: "Skeleton".into(),
                            ..Default::default()
                        },
                        before: None,
                    })?;
                    id
                };
                let object = ObjectRef::new(ObjectKind::Bone, &bone.id);
                match segment {
                    Some((spec, world)) => commands.create_bone_segment_in_pose(
                        part_id.into(),
                        spec,
                        world,
                        Default::default(),
                        &Default::default(),
                    )?,
                    None => commands.create_bone(Some(part_id.into()), bone)?,
                }
                Ok(object)
            })?;
        Ok(SceneObjectCreationPlan {
            projection,
            plan: CreationPlan::Object(preview),
        })
    }

    pub(crate) fn plan_drawn_bone(
        &self,
        selection: Option<&ObjectRef>,
        meshes: &[ObjectRef],
        start: crate::ModelPoint,
        end: crate::ModelPoint,
        parent_world: Option<zipzi_core::skeleton::BoneWorld>,
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        self.ensure_authoring_idle()?;
        let model = self.model();
        let first_mesh = meshes.first().and_then(|object| model.mesh(&object.id));
        let part = meshes
            .iter()
            .filter_map(|o| model.mesh(&o.id))
            .find(|mesh| !mesh.part_id.is_empty())
            .map(|mesh| ObjectRef::new(ObjectKind::Part, &mesh.part_id));
        let selection = selection.or(part.as_ref());
        self.plan_bone_creation(
            PaletteProjection::Skeleton,
            first_mesh
                .map(|mesh| mesh.name.trim())
                .filter(|name| !name.is_empty())
                .unwrap_or("Bone")
                .into(),
            selection.map(std::slice::from_ref).unwrap_or_default(),
            None,
            Some((
                [
                    [start.x.into(), start.y.into()],
                    [end.x.into(), end.y.into()],
                ],
                parent_world,
            )),
            meshes,
        )
    }

    /// A selected bone supplies local space. Selecting a Part creates a model-space root.
    fn bone_placement(
        &self,
        projection: PaletteProjection,
        selection: &[ObjectRef],
    ) -> anyhow::Result<(Option<String>, Option<(String, f32)>)> {
        anyhow::ensure!(
            matches!(
                projection,
                PaletteProjection::Skeleton | PaletteProjection::Organization
            ),
            AuthoringPlanningError::new("NO_SCENE_COLLECTION")
        );
        let model = self.model();
        match selection {
            [] => {
                let part = model
                    .bone_order()
                    .first()
                    .and_then(|id| model.bone_record(id))
                    .and_then(|record| record.part_id.as_ref().map(|p| p.as_str()));
                if let Some(id) = part {
                    self.ensure_editable(&[ObjectRef::new(ObjectKind::Part, id)])?;
                }
                Ok((part.map(str::to_owned), None))
            }
            [o] if o.kind == ObjectKind::Part && model.part(&o.id).is_some() => {
                self.ensure_editable(selection)?;
                Ok((Some(o.id.clone()), None))
            }
            [o] if o.kind == ObjectKind::Bone => {
                let record = model
                    .bone_record(&o.id)
                    .ok_or_else(|| AuthoringPlanningError::new("EXPECTED_BONE_OR_PART"))?;
                self.ensure_editable(selection)?;
                Ok((
                    record.part_id.as_ref().map(|p| p.as_str().to_owned()),
                    (projection == PaletteProjection::Skeleton)
                        .then(|| (o.id.clone(), record.bone.length)),
                ))
            }
            _ => anyhow::bail!(AuthoringPlanningError::new("EXPECTED_BONE_OR_PART")),
        }
    }

    fn deformation_creation_container(
        &self,
        kind: SceneObjectType,
        selection: &[ObjectRef],
    ) -> anyhow::Result<(Option<String>, Option<String>, bool)> {
        if let [object] = selection
            && object.kind == ObjectKind::Bone
        {
            anyhow::ensure!(
                matches!(
                    kind,
                    SceneObjectType::Mesh | SceneObjectType::Warp | SceneObjectType::Bone
                ),
                "Choose a Mesh, Warp or Bone"
            );
            let model = self.model();
            let bone = model
                .bone_record(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Missing bone"))?;
            return Ok((
                bone.part_id.as_ref().map(|p| p.as_str().to_owned()),
                Some(object.id.clone()),
                false,
            ));
        }
        let mut parents = Vec::new();
        let mut owners = Vec::new();
        for object in selection {
            anyhow::ensure!(
                matches!(
                    object.kind,
                    ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Bone
                ),
                AuthoringPlanningError::new("EXPECTED_DEFORMATION_MEMBERS")
            );
            // Only validate identity here. Full capabilities also scan deletion
            // dependencies; destination availability is checked by the caller.
            self.model()
                .require_object(object.kind.sdk_kind().unwrap(), &object.id)?;
            let owner = self
                .model()
                .organization_owner(&object.id)
                .map(str::to_owned);
            if selection.len() == 1 && object.kind == ObjectKind::Deformer {
                return Ok((owner, Some(object.id.clone()), false));
            }
            let model = self.model();
            let parent = model.scene_deformer_parent(&object.id).ok_or_else(|| {
                anyhow::anyhow!(AuthoringPlanningError::new("EXPECTED_DEFORMATION_MEMBERS"))
            })?;
            parents.push((!parent.is_empty()).then(|| parent.to_owned()));
            owners.push(owner);
        }
        let Some(parent) = parents.first().cloned() else {
            return Ok((None, None, false));
        };
        if parents.iter().any(|other| *other != parent) {
            return Ok((None, None, false));
        }
        let owner = owners.first().cloned().flatten();
        let owner = if owners.iter().all(|other| *other == owner) {
            owner
        } else {
            None
        };
        Ok((owner, parent, true))
    }

    fn deformer_creation_members(&self, selection: &[ObjectRef]) -> anyhow::Result<Vec<ObjectRef>> {
        if let [object] = selection
            && object.kind == ObjectKind::Bone
        {
            return Ok(Vec::new());
        }
        let mut members = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut parts = std::collections::HashSet::new();
        for object in selection {
            self.model().require_object(
                object
                    .kind
                    .sdk_kind()
                    .ok_or_else(|| anyhow::anyhow!("Expected a scene object"))?,
                &object.id,
            )?;
            if matches!(
                object.kind,
                ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Bone
            ) && seen.insert(object.id.clone())
            {
                members.push(object.clone());
            } else if object.kind == ObjectKind::Part {
                parts.insert(object.id.as_str());
            }
        }
        if !parts.is_empty() {
            let model = self.model();
            // Selecting a Part groups its artwork. Moving a skeleton below
            // the new Warp requires an explicit bone selection.
            for id in model.transform_order().iter().chain(model.mesh_order()) {
                let mut owner = model.organization_owner(id).unwrap_or("");
                while !owner.is_empty() {
                    if parts.contains(owner) {
                        if seen.insert(id.clone()) {
                            members.push(ObjectRef::new(
                                if model.mesh(id).is_some() {
                                    ObjectKind::Mesh
                                } else {
                                    ObjectKind::Deformer
                                },
                                id,
                            ));
                        }
                        break;
                    }
                    owner = model.part(owner).map_or("", |part| part.parent_id.as_str());
                }
            }
        }
        Ok(members)
    }

    fn scene_creation_name(&self, name: String, owner: Option<&str>) -> anyhow::Result<String> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Object name is required");
        let index = self.object_index();
        let names: std::collections::HashSet<_> = index
            .objects
            .iter()
            .filter(|info| {
                matches!(
                    info.reference.kind,
                    ObjectKind::Part
                        | ObjectKind::Mesh
                        | ObjectKind::Deformer
                        | ObjectKind::Offscreen
                ) && self.model().organization_owner(&info.reference.id) == owner
            })
            .map(|info| info.name.as_str())
            .collect();
        Ok(unique_name(name, |candidate| names.contains(candidate)))
    }

    // `after_selection` distinguishes sibling insertion from container append.
    // Availability only needs the owner; collection order is queried on creation.
    fn scene_creation_container(
        &self,
        selection: &[ObjectRef],
    ) -> anyhow::Result<(Option<String>, bool)> {
        let mut owners = Vec::new();
        for object in selection {
            anyhow::ensure!(
                matches!(
                    object.kind,
                    ObjectKind::Part
                        | ObjectKind::Mesh
                        | ObjectKind::Deformer
                        | ObjectKind::Bone
                        | ObjectKind::Offscreen
                ),
                "Expected organization tree members"
            );
            // Only validate identity here. Full capabilities also scan deletion
            // dependencies; destination availability is checked by the caller.
            self.model()
                .require_object(object.kind.sdk_kind().unwrap(), &object.id)?;
            if selection.len() == 1 && object.kind == ObjectKind::Part {
                return Ok((Some(object.id.clone()), false));
            }
            owners.push(
                self.model()
                    .organization_owner(&object.id)
                    .map(str::to_owned),
            );
        }
        let Some(owner) = owners.first().cloned() else {
            return Ok((None, false));
        };
        if owners.iter().any(|candidate| *candidate != owner) {
            return Ok((None, false));
        }
        Ok((owner, true))
    }

    fn scene_creation_location(
        &self,
        kind: SceneObjectType,
        selection: &[ObjectRef],
    ) -> anyhow::Result<(Option<String>, Option<String>)> {
        let (owner, after_selection) = self.scene_creation_container(selection)?;
        if !after_selection {
            return Ok((owner, None));
        }
        let order = self
            .model()
            .organization_collection(&OrganizationCollection::PartMembers {
                part_id: owner.clone(),
            })?;
        // The root projection displays Parts and unowned scene objects in
        // separate branches; each branch retains the SDK's complete order.
        let order: Vec<_> = order
            .iter()
            .filter(|handle| {
                owner.is_some()
                    || (self.model().part(handle).is_some()) == (kind == SceneObjectType::Part)
            })
            .collect();
        let selected: std::collections::HashSet<_> =
            selection.iter().map(|object| object.id.as_str()).collect();
        let before = order
            .iter()
            .rposition(|handle| selected.contains(handle.as_str()))
            .and_then(|index| order.get(index + 1))
            .map(|handle| (*handle).clone());
        Ok((owner, before))
    }

    pub fn execute_scene_object_creation(
        &mut self,
        plan: &SceneObjectCreationPlan,
    ) -> anyhow::Result<OperationResult> {
        match &plan.plan {
            CreationPlan::Object(plan) => {
                let receipt = self.publish_preview(plan)?;
                self.context.reconcile(&self.object_index());
                let mut result = self.authoring_result(receipt);
                result.suggested_selection = vec![plan.outcome.clone()];
                Ok(result)
            }
            CreationPlan::Organization(plan) => self.execute_organization_authoring(plan),
            CreationPlan::Scene(plan) => self.execute_scene_authoring(plan),
        }
    }
}

impl crate::Editor {
    /// UI creation uses the last active Modeling viewport for empty placement.
    /// Grouping still computes its origin from the frozen evaluated selection.
    pub fn plan_scene_object_creation_in(
        &self,
        projection: PaletteProjection,
        kind: SceneObjectType,
        name: String,
        selection: &[ObjectRef],
    ) -> anyhow::Result<SceneObjectCreationPlan> {
        let binding = self
            .active_session()
            .and_then(|s| s.modeling.active_viewport)
            .and_then(|viewport| self.viewport_binding(viewport))
            .filter(|b| self.viewport_binding_valid(*b))
            .or_else(|| self.primary_viewport_binding());
        let center = binding.and_then(|binding| {
            let metrics = self.viewport_metrics(binding.viewport)?;
            let transform = crate::ViewportTransform::new(metrics, self.viewport_view(binding)?)?;
            Some(transform.to_model(crate::ViewportPoint {
                x: metrics.width / 2.,
                y: metrics.height / 2.,
            }))
        });
        self.document()
            .ok_or_else(|| anyhow::anyhow!("No active document"))?
            .plan_scene_object_creation_at(projection, kind, name, selection, center)
    }

    pub fn execute_scene_object_creation(
        &mut self,
        document: crate::DocumentId,
        plan: &SceneObjectCreationPlan,
    ) -> anyhow::Result<OperationResult> {
        self.ensure_authoring_target(document, "Scene creation")?;
        anyhow::ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling),
            "Modeling context changed"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| document.execute_scene_object_creation(plan))
    }
}
