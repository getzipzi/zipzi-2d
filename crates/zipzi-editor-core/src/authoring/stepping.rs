//! Palette step semantics over complete native collections. A read-only COW
//! candidate validates all blocks; execution composes native edits in one SDK
//! transaction. Domain locks, source closure and order validation stay native.
use super::moving::{MovePlan, PaletteMovePlan, PaletteProjection};
use super::*;
use anyhow::{Result, anyhow};
use std::collections::{HashMap, HashSet};
use zipzi_contract::document::OrganizationCollection as Collection;
use zipzi_contract::document::OrganizationEdit;

#[derive(Debug)]
pub struct PaletteMovePlanningError(pub(super) zipzi_core::Status);
impl PaletteMovePlanningError {
    pub fn code(&self) -> &str {
        &self.0.code
    }
}
impl std::fmt::Display for PaletteMovePlanningError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.0.code, self.0.message)
    }
}
impl std::error::Error for PaletteMovePlanningError {}
fn failure(status: zipzi_core::Status) -> anyhow::Error {
    PaletteMovePlanningError(status).into()
}

struct StepGroup {
    members: Vec<String>,
    selected: Vec<String>,
    parameter_collection: Option<Collection>,
}

impl Document {
    pub fn plan_palette_steps(
        &self,
        projection: PaletteProjection,
        objects: &[ObjectRef],
        down: bool,
    ) -> Result<PaletteMovePlan> {
        self.ensure_authoring_idle()?;
        let first = objects
            .first()
            .ok_or_else(|| anyhow!("Select an object first"))?;
        let source = self.session.capture_authoring();
        let model = source.captured.snapshot.document();
        let ids: Vec<_> = objects.iter().map(|o| o.id.clone()).collect();
        let hierarchy = projection.hierarchy();
        let layout = hierarchy.map(|h| model.hierarchy_layout(h));
        let index = self.object_index();
        let mut groups = Vec::<StepGroup>::new();
        let mut slots = HashMap::new();
        let selected: HashSet<_> = ids.iter().map(String::as_str).collect();
        if selected.len() != objects.len() {
            return Err(failure(zipzi_core::Status::error(
                "INVALID_SELECTION",
                "Select distinct objects",
            )));
        }
        if projection == PaletteProjection::Parameters {
            model.organization_subtree_unlocked(&ids).map_err(failure)?;
        }
        for object in objects {
            anyhow::ensure!(
                index.get(object).is_some() && object.kind != ObjectKind::DrawOrderGroup,
                "Source identity changed"
            );
            if self.object_state(object).locked() {
                return Err(failure(zipzi_core::Status::error(
                    "OBJECT_LOCKED",
                    &object.id,
                )));
            }
            let (key, members, collection) = if let Some(layout) = &layout {
                if projection == PaletteProjection::Deformation
                    && (layout.parent(&first.id).is_some() || layout.parent(&object.id).is_some())
                    && !layout.are_siblings(&first.id, &object.id)
                {
                    return Err(failure(zipzi_core::Status::error(
                        "PALETTE_DEFORMATION_SIBLINGS",
                        "Choose deformation siblings",
                    )));
                }
                if projection == PaletteProjection::Organization && object.kind == ObjectKind::Part
                {
                    model
                        .organization_subtree_unlocked(std::slice::from_ref(&object.id))
                        .map_err(failure)?;
                }
                if layout.has_selected_ancestor(&object.id, &selected) {
                    continue;
                }
                let members = layout
                    .siblings(&object.id)
                    .ok_or_else(|| anyhow!("Object is outside this hierarchy"))?;
                ((None, members.first().copied()), Some(members), None)
            } else {
                self.organization_authoring_capabilities(object)?;
                let parent = model.organization_owner(&object.id);
                let owner = parent.map(str::to_owned);
                let mut ancestor = owner.as_deref();
                while let Some(id) = ancestor {
                    if selected.contains(id) {
                        break;
                    }
                    ancestor = model.organization_owner(id);
                }
                if ancestor.is_some() {
                    continue;
                }
                let collection = match object.kind {
                    ObjectKind::Parameter => Collection::Parameters { group_id: owner },
                    ObjectKind::ParameterGroup => Collection::ParameterGroups { parent_id: owner },
                    _ => anyhow::bail!("Choose parameters or folders"),
                };
                ((Some(object.kind), parent), None, Some(collection))
            };
            let slot = match slots.entry(key) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let members = if let Some(members) = members {
                        members.iter().map(|id| id.to_string()).collect()
                    } else {
                        model
                            .organization_collection(collection.as_ref().unwrap())
                            .map_err(failure)?
                    };
                    let slot = groups.len();
                    groups.push(StepGroup {
                        members,
                        selected: Vec::new(),
                        parameter_collection: collection,
                    });
                    entry.insert(slot);
                    slot
                }
            };
            groups[slot].selected.push(object.id.clone());
        }
        let mut candidate = source.begin_draft("Move palette selection")?;
        for StepGroup {
            members,
            selected: sources,
            parameter_collection: collection,
        } in groups
        {
            let selected: HashSet<_> = sources.iter().map(String::as_str).collect();
            let mut blocks = Vec::new();
            let mut start = 0;
            while start < members.len() {
                if !selected.contains(members[start].as_str()) {
                    start += 1;
                    continue;
                }
                let mut end = start + 1;
                while end < members.len() && selected.contains(members[end].as_str()) {
                    end += 1;
                }
                blocks.push((start, end));
                start = end;
            }
            if down {
                blocks.reverse();
            }
            for (start, end) in blocks {
                let neighbor = if down {
                    members.get(end)
                } else {
                    start.checked_sub(1).and_then(|i| members.get(i))
                };
                let Some(neighbor) = neighbor else {
                    continue;
                };
                let block = &members[start..end];
                if let Some(projection) = hierarchy {
                    candidate.batch(|commands| {
                        commands.reorder_siblings(projection, block, neighbor, down)
                    })?;
                } else {
                    let collection = collection.as_ref().unwrap();
                    let before = if down {
                        let model = candidate.candidate_document();
                        let current = model.organization_collection(collection).map_err(failure)?;
                        let i = current
                            .iter()
                            .position(|id| id == neighbor)
                            .ok_or_else(|| anyhow!("Step anchor no longer exists"))?;
                        current.get(i + 1).cloned()
                    } else {
                        Some(neighbor.clone())
                    };
                    candidate.batch(|commands| {
                        commands
                            .edit_organization(OrganizationEdit::Move {
                                ids: block.to_vec(),
                                destination: collection.clone(),
                                before,
                            })
                            .map(|_| ())
                    })?;
                }
            }
        }
        Ok(PaletteMovePlan(MovePlan::PaletteEdit(
            crate::EditPreview::from_candidate(candidate, source.captured.snapshot.clone(), ())?,
        )))
    }

    pub(super) fn execute_palette_edit(
        &mut self,
        plan: &crate::EditPreview<()>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        let receipt = plan.publish(&mut self.session)?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.pristine_blank = None;
            self.consume_authoring_receipt(&receipt, Some(plan.baseline().document()));
            self.reconcile_parameter_preview()?;
            self.context.reconcile(&self.object_index());
        }
        Ok(self.authoring_result(receipt))
    }
}
