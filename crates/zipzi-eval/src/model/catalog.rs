//! Immutable, ordered game bindings. Display names never serve as implicit IDs.
use super::*;
use zipzi_contract::{
    document::{ExpressionAsset, ModelTargetRef},
    model::{Canvas, Parameter, Part},
};

#[derive(Clone, Default)]
pub struct Metadata {
    pub canvas: Option<Canvas>,
    pub expression_registrations: Vec<ExpressionRegistration>,
    pub groups: Vec<(String, String)>,
    /// None denotes absent source metadata. Some([]) is an explicitly empty list.
    pub hit_areas: Option<Vec<HitRegistration>>,
}

/// One occurrence in source order. The asset indexes CompiledModel::expressions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionRegistration {
    pub id: String,
    pub asset: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HitRegistration {
    pub id: String,
    pub name: String,
    pub target: ModelTargetRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Parameter,
    Part,
    Expression,
    Mesh,
    Bone,
    Slot,
    Attachment,
    Skin,
    Motion,
    MotionGroup,
    HitArea,
}
#[derive(Debug, Clone, Copy)]
pub enum Lookup<'a> {
    Id(&'a str),
    RuntimeId(&'a str),
    Name(&'a str),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    generation: u64,
    namespace: u64,
    kind: ObjectKind,
    index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub canvas: bool,
    pub hit_registrations: bool,
    pub bounding_boxes: bool,
    pub points: bool,
    pub skeletal_physics: bool,
    pub parameter_physics: bool,
    pub expressions: bool,
    pub motions: bool,
}

pub(super) fn namespace_key(namespace: &str) -> u64 {
    // Only used to refine a generation mismatch diagnostic.
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    namespace.hash(&mut hash);
    hash.finish()
}

impl Program {
    pub(super) fn check_handle(&self, generation: u64, namespace: u64) -> Result<(), Status> {
        if self.generation == generation {
            Ok(())
        } else if self.namespace_key == namespace {
            Err(Status::error("STALE_HANDLE", "Rebind after model reload"))
        } else {
            Err(Status::error(
                "FOREIGN_HANDLE",
                "Handle belongs to a different model",
            ))
        }
    }
}

impl CompiledModel {
    fn inputs(&self) -> Option<&ControlInput> {
        self.0.controls.as_ref().map(|c| &c.input)
    }
    pub fn canvas(&self) -> Option<Canvas> {
        self.0.metadata.canvas
    }
    pub fn motion_groups(&self) -> &[(String, String)] {
        &self.0.metadata.groups
    }
    pub fn hit_areas(&self) -> Option<&[HitRegistration]> {
        self.0.metadata.hit_areas.as_deref()
    }
    pub fn parameters(&self) -> &[Parameter] {
        self.inputs().map_or(&[], |v| &v.parameters)
    }
    pub fn parts(&self) -> &[Part] {
        self.inputs().map_or(&[], |v| &v.parts)
    }
    pub fn expression_registrations(&self) -> &[ExpressionRegistration] {
        &self.0.metadata.expression_registrations
    }
    pub fn expressions(&self) -> &[ExpressionAsset] {
        self.inputs().map_or(&[], |v| &v.expressions)
    }
    pub fn blink_targets(&self) -> &[String] {
        self.inputs().map_or(&[], |v| &v.blink)
    }
    pub fn lip_targets(&self) -> &[String] {
        self.inputs().map_or(&[], |v| &v.lip)
    }
    pub fn breath_targets(&self) -> &[String] {
        self.inputs().map_or(&[], |v| &v.breath)
    }
    pub fn meshes(&self) -> impl ExactSizeIterator<Item = &Mesh> {
        self.0.meshes.iter().map(|g| &g.data.mesh)
    }
    pub fn capabilities(&self) -> Capabilities {
        let shapes = || self.0.rig.members().filter_map(SlotMember::control);
        Capabilities {
            canvas: self.canvas().is_some(),
            hit_registrations: self.hit_areas().is_some(),
            bounding_boxes: shapes().any(|s| matches!(s.kind, ControlKind::BoundingBox)),
            points: shapes().any(|s| matches!(s.kind, ControlKind::Point { .. })),
            skeletal_physics: self
                .0
                .rig
                .constraints
                .iter()
                .any(|c| matches!(c.kind, ConstraintKind::Physics(_))),
            parameter_physics: self.inputs().is_some_and(|v| v.physics.is_some()),
            expressions: !self.expressions().is_empty(),
            motions: !self.0.motions.is_empty(),
        }
    }
    pub fn hit_target(&self, area: &HitRegistration) -> Result<Binding, Status> {
        match &area.target {
            ModelTargetRef::Resolved { object_id } => self
                .bind(ObjectKind::Mesh, Lookup::Id(object_id))
                .map_err(|_| {
                    Status::error("MISSING_HIT_MESH", format!("{} -> {object_id}", area.id))
                }),
            ModelTargetRef::Unresolved { runtime_id } => Err(Status::error(
                "UNRESOLVED_HIT_MESH",
                format!("{} -> {runtime_id}", area.id),
            )),
            ModelTargetRef::Unspecified => Err(Status::error("UNSPECIFIED_HIT_MESH", &area.id)),
        }
    }
    pub fn hit_issues(&self) -> impl Iterator<Item = Status> + '_ {
        self.hit_areas()
            .into_iter()
            .flatten()
            .filter_map(|a| self.hit_target(a).err())
    }
    fn objects(
        &self,
        kind: ObjectKind,
    ) -> Box<dyn Iterator<Item = (&str, &str, Option<&str>)> + '_> {
        use ObjectKind::*;
        match kind {
            Parameter => Box::new(
                self.parameters()
                    .iter()
                    .map(|p| (p.id.as_str(), p.name.as_str(), Some(p.runtime_id.as_str()))),
            ),
            Part => Box::new(
                self.parts()
                    .iter()
                    .map(|p| (p.id.as_str(), p.name.as_str(), Some(p.runtime_id.as_str()))),
            ),
            Mesh => Box::new(
                self.meshes()
                    .map(|p| (p.id.as_str(), p.name.as_str(), Some(p.runtime_id.as_str()))),
            ),
            Expression => Box::new(self.expression_registrations().iter().map(|p| {
                (
                    p.id.as_str(),
                    self.expressions()[p.asset].name.as_str(),
                    None,
                )
            })),
            Bone => Box::new(
                self.bones()
                    .iter()
                    .map(|p| (p.id.as_str(), p.name.as_str(), None)),
            ),
            Slot => Box::new(
                self.slots()
                    .iter()
                    .map(|p| (p.id.as_str(), p.name.as_str(), None)),
            ),
            Attachment => Box::new(
                self.0
                    .rig
                    .members()
                    .map(|p| (p.target_id(), p.name(), None)),
            ),
            Skin => Box::new(
                self.skins()
                    .map(|(_, p)| (p.id.as_str(), p.name.as_str(), None)),
            ),
            Motion => Box::new(self.motions().map(|(_, p)| (p.id(), p.name(), None))),
            MotionGroup => Box::new(
                self.motion_groups()
                    .iter()
                    .map(|(id, name)| (id.as_str(), name.as_str(), None)),
            ),
            HitArea => Box::new(
                self.hit_areas()
                    .into_iter()
                    .flatten()
                    .map(|p| (p.id.as_str(), p.name.as_str(), None)),
            ),
        }
    }
    pub fn bind(&self, kind: ObjectKind, key: Lookup<'_>) -> Result<Binding, Status> {
        use Lookup::*;
        let (Id(value) | RuntimeId(value) | Name(value)) = key;
        let error = |code| Status::error(code, format!("{kind:?} {key:?}"));
        if value.is_empty() {
            return Err(error("EMPTY_LOOKUP"));
        }
        if matches!(key, RuntimeId(_))
            && !matches!(
                kind,
                ObjectKind::Parameter | ObjectKind::Part | ObjectKind::Mesh
            )
        {
            return Err(error("UNSUPPORTED_RUNTIME_ID"));
        }
        let mut found =
            self.objects(kind)
                .enumerate()
                .filter(|(_, (id, name, source))| match key {
                    Id(v) => v == *id,
                    RuntimeId(v) => Some(v) == *source,
                    Name(v) => v == *name,
                });
        let (index, _) = found.next().ok_or_else(|| error("MISSING_BINDING"))?;
        if found.next().is_some() {
            return Err(error("AMBIGUOUS_BINDING"));
        }
        Ok(Binding {
            generation: self.0.generation,
            namespace: self.0.namespace_key,
            kind,
            index,
        })
    }
    pub(super) fn binding_index(
        &self,
        binding: Binding,
        kind: ObjectKind,
    ) -> Result<usize, Status> {
        self.0.check_handle(binding.generation, binding.namespace)?;
        if kind != binding.kind {
            return Err(Status::error(
                "WRONG_BINDING_KIND",
                format!("Expected {kind:?}"),
            ));
        }
        Ok(binding.index)
    }
    pub fn bound_id(&self, binding: Binding) -> Result<&str, Status> {
        let index = self.binding_index(binding, binding.kind)?;
        Ok(self.objects(binding.kind).nth(index).unwrap().0)
    }
}
