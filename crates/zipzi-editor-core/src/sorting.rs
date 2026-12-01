//! Persistent palette moves, validated against the complete document projection.
use crate::{Document, ObjectRef};
use anyhow::{Result, anyhow, ensure};
use zipzi_contract::document::OrganizationCollection as C;
use zipzi_contract::document::OrganizationEdit as E;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReorderPosition {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParameterDestination {
    Parameter {
        id: String,
        position: ReorderPosition,
    },
    Group(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrganizationDestination {
    Sibling {
        target: ObjectRef,
        position: ReorderPosition,
    },
    /// Append to a Part, or remove the Part assignment with `None`.
    Part(Option<String>),
}

impl Document {
    pub fn move_organization(
        &mut self,
        source: &ObjectRef,
        destination: OrganizationDestination,
    ) -> Result<()> {
        let Some(prepared) = self.prepare_organization_move(source, destination)? else {
            return Ok(());
        };
        self.finish_edit()?;
        let plan = self.plan_organization_authoring(prepared.intent)?;
        self.execute_organization_authoring(&plan)?;
        Ok(())
    }
    pub(crate) fn prepare_organization_move(
        &self,
        source: &ObjectRef,
        destination: OrganizationDestination,
    ) -> Result<Option<OrganizationMove>> {
        self.ensure_tree_editable(source, false)?;
        let (parent, before) = match destination {
            OrganizationDestination::Part(parent) => (parent, None),
            OrganizationDestination::Sibling { target, position } => {
                if source == &target {
                    return Ok(None);
                }
                ensure!(
                    self.object_index().get(&target).is_some(),
                    "Target no longer exists"
                );
                self.ensure_editable(std::slice::from_ref(&target))?;
                let parent = self
                    .model()
                    .organization_owner(&target.id)
                    .map(str::to_owned);
                let collection = C::PartMembers {
                    part_id: parent.clone(),
                };
                let before =
                    placement_after(&self.model(), &collection, &source.id, &target.id, position)?;
                (parent, before)
            }
        };
        let intent = E::Move {
            ids: vec![source.id.clone()],
            destination: C::PartMembers { part_id: parent },
            before,
        };
        let plan = self.plan_organization_authoring(intent.clone())?;
        Ok((!plan.is_noop()).then_some(OrganizationMove { intent }))
    }
    pub fn reorder_tree(
        &mut self,
        deformer: bool,
        source: &ObjectRef,
        target: &ObjectRef,
        position: ReorderPosition,
    ) -> Result<()> {
        let projection = if deformer {
            crate::PaletteProjection::Deformation
        } else {
            crate::PaletteProjection::Organization
        };
        if deformer {
            ensure!(
                self.model()
                    .hierarchy_layout(projection.hierarchy().unwrap())
                    .are_siblings(&source.id, &target.id),
                "Choose deformation siblings"
            );
        }
        self.finish_edit()?;
        let plan = self.plan_palette_move(crate::PaletteMove {
            projection,
            sources: vec![source.clone()],
            target: Some(target.clone()),
            position: match position {
                ReorderPosition::Before => crate::PalettePosition::Before,
                ReorderPosition::After => crate::PalettePosition::After,
            },
        })?;
        self.execute_palette_move(&plan)?;
        Ok(())
    }
    pub fn move_parameter(
        &mut self,
        source: &str,
        destination: ParameterDestination,
    ) -> Result<()> {
        let (group, before) = match destination {
            ParameterDestination::Group(group) => (group, None),
            ParameterDestination::Parameter { id, position } => {
                if source == id {
                    return Ok(());
                }
                ensure!(
                    self.model().parameter(&id).is_some(),
                    "Target parameter no longer exists"
                );
                let group = self.model().parameter_group_for(&id).map(str::to_owned);
                let collection = C::Parameters {
                    group_id: group.clone(),
                };
                let before = placement_after(&self.model(), &collection, source, &id, position)?;
                (group, before)
            }
        };
        self.finish_edit()?;
        let plan = self.plan_organization_authoring(E::Move {
            ids: vec![source.into()],
            destination: C::Parameters { group_id: group },
            before,
        })?;
        self.execute_organization_authoring(&plan)?;
        Ok(())
    }
    pub fn reorder_parameter_group(
        &mut self,
        source: &str,
        target: &str,
        position: ReorderPosition,
    ) -> Result<()> {
        if source == target {
            return Ok(());
        }
        let model_read_guard_38 = self.model();
        let group = model_read_guard_38
            .parameter_group(target)
            .ok_or_else(|| anyhow!("Target group no longer exists"))?;
        let collection = C::ParameterGroups {
            parent_id: group.parent_id.clone(),
        };
        let before = placement_after(&self.model(), &collection, source, target, position)?;
        drop(model_read_guard_38);
        self.finish_edit()?;
        let plan = self.plan_organization_authoring(E::Move {
            ids: vec![source.into()],
            destination: collection,
            before,
        })?;
        self.execute_organization_authoring(&plan)?;
        Ok(())
    }
}
fn placement_after(
    d: &zipzi_core::state::DocumentState,
    c: &C,
    source: &str,
    target: &str,
    position: ReorderPosition,
) -> Result<Option<String>> {
    if position == ReorderPosition::Before {
        return Ok(Some(target.into()));
    }
    let members = d
        .organization_collection(c)
        .map_err(|s| anyhow!("{}: {}", s.code, s.message))?;
    let members: Vec<_> = members
        .into_iter()
        .filter(|id| {
            id != source
                && (!matches!(c, C::PartMembers { part_id: None })
                    || d.part(id).is_some() == d.part(target).is_some())
        })
        .collect();
    let index = members
        .iter()
        .position(|id| id == target)
        .ok_or_else(|| anyhow!("Target no longer exists"))?;
    Ok(members.get(index + 1).cloned())
}
pub(crate) fn ordered_parameter_ids(model: &zipzi_core::state::DocumentState) -> Vec<String> {
    model.ordered_parameter_ids()
}
pub(crate) struct OrganizationMove {
    intent: E,
}
impl OrganizationMove {
    pub(crate) fn apply(
        self,
        edit: &mut zipzi_sdk::Commands<'_>,
        _source: &ObjectRef,
    ) -> std::result::Result<(), zipzi_core::Status> {
        edit.edit_organization(self.intent).map(|_| ())
    }
}
