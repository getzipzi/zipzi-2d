//! These rows share an owner across several destinations. They never enter
//! ordinary grid selection, so a multi-row K cannot resize a shared table.
use super::{GridRow, ParameterTimeline};
use crate::{ObjectIndex, ObjectKind as K, ObjectRef, OrdinaryGridSource};
use zipzi_core::{OffscreenLookup, state::DocumentState};

#[derive(Debug, Clone)]
pub struct SharedSampleRow {
    pub owner: ObjectRef,
    pub label: String,
    pub users: Vec<ObjectRef>,
    pub keys: Vec<f32>,
    pub base: Option<f32>,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleState {
    Table {
        stored: bool,
        base: bool,
    },
    Constraint {
        stored: bool,
        weight: f32,
    },
    Offscreen {
        cell: usize,
        slot: Option<usize>,
        slots: usize,
        references: usize,
        opacity: f32,
    },
    Glue {
        cell: usize,
        strength: f32,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum SampleAction {
    Insert,
    Delete,
    SetBase,
    Weight(f32),
    Map(Option<usize>),
    MakeLocal,
    Opacity(f32),
    Strength(f32),
}

pub(super) fn rows(
    model: &DocumentState,
    index: &ObjectIndex,
    grids: &[GridRow],
    axis: &str,
) -> Vec<SharedSampleRow> {
    let mut rows = vec![];
    for (i, row) in grids
        .iter()
        .enumerate()
        .filter(|(_, r)| r.target.kind == K::Part)
    {
        if let Some(os) = model.offscreen_for_part(&row.target.id) {
            rows.push(SharedSampleRow {
                owner: ObjectRef::new(K::Offscreen, &os.id),
                label: format!("{} · Offscreen · {}", row.label, os.name),
                users: vec![row.target.clone()],
                keys: row.axes[row.horizontal].keys.clone(),
                base: None,
                parent: Some(i),
            });
        }
    }
    let mut users = std::collections::HashMap::<&str, Vec<ObjectRef>>::new();
    for b in index.bindings.iter().filter(|b| b.blend) {
        let Some(binding) = model.blend_binding(&b.reference.id) else {
            continue;
        };
        for id in std::iter::once(&binding.key_table_id).chain(&binding.constraint_ids) {
            users.entry(id).or_default().push(b.target.clone());
        }
    }
    let mut add = |owner: ObjectRef, kind: &str, keys: Vec<f32>, base| {
        let users = users.remove(owner.id.as_str()).unwrap_or_default();
        let names = users
            .iter()
            .map(|u| index.name(u))
            .collect::<Vec<_>>()
            .join(", ");
        let label = if names.is_empty() {
            format!("{kind} · {}", owner.id)
        } else {
            format!("{kind} × {} · {names}", users.len())
        };
        rows.push(SharedSampleRow {
            owner,
            label,
            users,
            keys,
            base,
            parent: None,
        });
    };
    for id in model.blend_key_table_order() {
        if let Some(t) = model.blend_key_table(id).filter(|t| t.parameter_id == axis) {
            add(
                ObjectRef::new(K::BlendKeyTable, id),
                "BlendShape",
                t.keys.clone(),
                t.keys.get(t.base_key_idx).copied(),
            );
        }
    }
    for id in model.blend_constraint_order() {
        if let Some(c) = model
            .blend_constraint(id)
            .filter(|c| c.parameter_id == axis)
        {
            add(
                ObjectRef::new(K::BlendConstraint, id),
                "BlendShape · Weight",
                c.keys.clone(),
                None,
            );
        }
    }
    rows
}
impl ParameterTimeline {
    /// Keep the Part's reference ticks but fill only mapped Offscreen
    /// samples at the current slice. A negative slot is neutral.
    pub fn mapped_samples(
        &self,
        model: &DocumentState,
        row: &SharedSampleRow,
    ) -> Option<Vec<bool>> {
        let n = row.parent?;
        let grid = &self.rows[n];
        let os = model.offscreen(&row.owner.id)?;
        let mut inputs = self.inputs.clone();
        let axis = &grid.axes[grid.horizontal].parameter_id;
        Some(
            row.keys
                .iter()
                .map(|&value| {
                    *inputs.get_mut(axis).expect("assigned axis") = value;
                    zipzi_core::evaluation::stored_keyform_slot(model, &inputs, &grid.axes)
                        .and_then(|cell| os.keyform_index(cell, Some(grid.size)).ok().flatten())
                        .is_some()
                })
                .collect(),
        )
    }

    fn stored_cell(&self, model: &DocumentState, n: usize) -> Option<usize> {
        if !self.has_keyform(n) || self.rows[n].extracted {
            return None;
        }
        let address = self
            .cell(n)?
            .coordinates()
            .iter()
            .map(|c| (c.axis.clone(), c.sample.clone()))
            .collect();
        OrdinaryGridSource::resolve(model, &self.rows[n].binding_ref(), Some(&address))?.slot
    }
    pub fn sample_state(&self, model: &DocumentState, owner: &ObjectRef) -> Option<SampleState> {
        if owner.kind == K::Glue {
            let n = self.rows.iter().position(|g| g.target == *owner)?;
            let cell = self.stored_cell(model, n)?;
            return Some(SampleState::Glue {
                cell,
                strength: model
                    .glue(&owner.id)?
                    .binding
                    .as_ref()?
                    .keyforms
                    .get(cell)?
                    .intensity,
            });
        }
        let row = self.shared.iter().find(|r| r.owner == *owner)?;
        let stored = row.keys.contains(&self.cursor);
        Some(match owner.kind {
            K::BlendKeyTable => SampleState::Table {
                stored,
                base: row.base == Some(self.cursor),
            },
            K::BlendConstraint => SampleState::Constraint {
                stored,
                weight: zipzi_core::evaluation::evaluate_constraint(
                    model.blend_constraint(&owner.id)?,
                    self.cursor,
                ),
            },
            K::Offscreen => {
                let n = row.parent?;
                let cell = self.stored_cell(model, n)?;
                let os = model.offscreen(&owner.id)?;
                let slot = os.keyform_index(cell, Some(self.rows[n].size)).ok()?;
                let references = slot.map_or(0, |i| {
                    os.part_keyform_indices
                        .iter()
                        .filter(|&&v| v == i as i32)
                        .count()
                });
                SampleState::Offscreen {
                    cell,
                    slot,
                    slots: os.keyforms.len(),
                    references,
                    opacity: slot.map_or(1., |i| os.keyforms[i].opacity),
                }
            }
            _ => return None,
        })
    }
}
