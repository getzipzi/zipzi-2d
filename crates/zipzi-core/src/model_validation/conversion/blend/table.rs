//! Edit and validate the shared table once, then map every binding by sample ID.
use super::*;
use std::collections::HashMap;

impl Model<'_> {
    pub(super) fn edit_blend_table(
        &self,
        old: &BlendShapeKeyTable,
        operation: &BlendTableOperation,
        losses: &mut Vec<String>,
    ) -> Result<(BlendShapeKeyTable, bool), Status> {
        let id = &old.id;
        let mut table = old.clone();
        let mut rebase = false;
        match operation {
            BlendTableOperation::Insert { sample } => {
                if !valid_uuid(&sample.id) || self.contains_id(&sample.id) {
                    return Err(Status::error("DUPLICATE_ID", &sample.id));
                }
                if !sample.value.is_finite() || table.keys.contains(&sample.value) {
                    return Err(Status::error("INVALID_KEYS", id));
                }
                if table.samples.is_empty() {
                    table.base_sample_id = sample.id.clone();
                }
                table.samples.push(sample.clone());
            }
            BlendTableOperation::Move { sample_id, value } => {
                let sample = table
                    .samples
                    .iter_mut()
                    .find(|s| s.id == *sample_id)
                    .ok_or_else(|| Status::error("MISSING_SAMPLE", sample_id))?;
                if sample.value != *value {
                    losses.push(format!(
                        "{id}: sample {sample_id} changes parameter placement"
                    ));
                }
                sample.value = *value;
            }
            BlendTableOperation::Delete {
                sample_id,
                replacement_base,
            } => {
                let i = table
                    .samples
                    .iter()
                    .position(|s| s.id == *sample_id)
                    .ok_or_else(|| Status::error("MISSING_SAMPLE", sample_id))?;
                if table.samples.len() == 1 {
                    return Err(Status::error(
                        "LAST_BLEND_SAMPLE",
                        "Clear the parameter/table explicitly",
                    ));
                }
                if *sample_id == table.base_sample_id {
                    table.base_sample_id = replacement_base
                        .clone()
                        .ok_or_else(|| Status::error("BASE_REPLACEMENT_REQUIRED", sample_id))?;
                    rebase = true;
                }
                table.samples.remove(i);
                losses.push(format!(
                    "{id}: removed sample {sample_id} and its interpolation slice"
                ));
            }
            BlendTableOperation::SetBase { sample_id } => {
                if !table.samples.iter().any(|s| s.id == *sample_id) {
                    return Err(Status::error("MISSING_SAMPLE", sample_id));
                }
                rebase = table.base_sample_id != *sample_id;
                table.base_sample_id = sample_id.clone();
            }
            BlendTableOperation::SetParameter { parameter_id } => {
                if table.parameter_id != *parameter_id {
                    losses.push(format!("{id}: driver/availability changes"));
                }
                table.parameter_id = parameter_id.clone()
            }
            BlendTableOperation::RemapParameter {
                parameter_id,
                policy,
            } => {
                if table.parameter_id != *parameter_id {
                    losses.push(format!("{id}: driver parameter placement changes"));
                }
                let previous = self
                    .get_parameter(&old.parameter_id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", &old.parameter_id))?;
                let next = self
                    .get_parameter(parameter_id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", parameter_id))?;
                if *policy == ParameterRangePolicy::MapKeyValues {
                    for sample in &mut table.samples {
                        sample.value = super::super::range::map_value(
                            sample.value,
                            previous.minimum,
                            previous.maximum,
                            next.minimum,
                            next.maximum,
                        );
                    }
                }
                table.parameter_id = parameter_id.clone();
            }
        }
        table.samples.sort_by(|a, b| a.value.total_cmp(&b.value));
        table.keys.clear();
        self.normalize_table(&mut table)?;
        self.validate_blend_key_table(&table).into_result()?;
        Ok((table, rebase))
    }
}

// Validated bindings have exactly one form per sample in table order. A
// missing slot denotes a new sample and requires interpolation.
pub(super) struct SampleMap<'a> {
    old: &'a BlendShapeKeyTable,
    table: &'a BlendShapeKeyTable,
    old_slots: Vec<Option<usize>>,
    inserted: Vec<&'a BindingSample>,
}

impl<'a> SampleMap<'a> {
    pub(super) fn new(old: &'a BlendShapeKeyTable, table: &'a BlendShapeKeyTable) -> Self {
        let by_id: HashMap<_, _> = old
            .samples
            .iter()
            .enumerate()
            .map(|(i, sample)| (sample.id.as_str(), i))
            .collect();
        let mut old_slots = Vec::with_capacity(table.samples.len());
        let mut inserted = Vec::new();
        for sample in &table.samples {
            let slot = by_id.get(sample.id.as_str()).copied();
            if slot.is_none() {
                inserted.push(sample);
            }
            old_slots.push(slot);
        }
        Self {
            old,
            table,
            old_slots,
            inserted,
        }
    }

    fn previous_delta(
        &self,
        binding: &BlendShapeBinding,
        width: usize,
        slot: usize,
    ) -> DeltaVector {
        if slot == self.old.base_key_idx {
            DeltaVector::zero(width)
        } else {
            deltas::pack(&binding.keyforms, slot)
        }
    }

    pub(super) fn rebase_offset(
        &self,
        binding: &BlendShapeBinding,
        width: usize,
    ) -> Result<DeltaVector, Status> {
        let slot = self.old_slots[self.table.base_key_idx]
            .ok_or_else(|| Status::error("MISSING_SAMPLE", &self.table.base_sample_id))?;
        let mut masks = (0..self.old.samples.len())
            .filter(|i| *i != self.old.base_key_idx)
            .map(|i| deltas::color_mask(&binding.keyforms, i));
        if let Some(first) = masks.next() {
            if masks.any(|mask| mask != first) {
                return Err(Status::error(
                    "OPTIONAL_CHANNEL_NOT_REPRESENTABLE",
                    &binding.id,
                ));
            }
        }
        Ok(self.previous_delta(binding, width, slot))
    }

    pub(super) fn remap(
        &self,
        binding: &BlendShapeBinding,
        width: usize,
        offset: Option<&DeltaVector>,
        control: &ConversionControl,
    ) -> Result<BlendShapeBinding, Status> {
        let keyforms = match offset {
            Some(offset) => self.rebase(binding, width, offset, control)?,
            None => {
                let mut inserted = Vec::with_capacity(self.inserted.len());
                for sample in &self.inserted {
                    control.check()?;
                    let delta = if self.old.samples.is_empty() {
                        DeltaVector::zero(width)
                    } else {
                        deltas::sample(self.old, &binding.keyforms, sample.value, width)?
                    };
                    if delta.values.iter().any(|v| !v.is_finite()) {
                        return Err(Status::error("NON_FINITE", &binding.id));
                    }
                    inserted.push((sample.id.clone(), delta));
                }
                deltas::merge_samples(
                    &binding.keyforms,
                    deltas::unpack(binding.target_kind, inserted),
                    &self.old_slots,
                    control,
                )?
            }
        };
        Ok(BlendShapeBinding {
            id: binding.id.clone(),
            target_id: binding.target_id.clone(),
            target_kind: binding.target_kind,
            key_table_id: binding.key_table_id.clone(),
            constraint_ids: binding.constraint_ids.clone(),
            constraint_mix: binding.constraint_mix,
            keyforms,
        })
    }

    // A base change can move or remove a sample, but never creates one.
    fn rebase(
        &self,
        binding: &BlendShapeBinding,
        width: usize,
        offset: &DeltaVector,
        control: &ConversionControl,
    ) -> Result<DeltaKeyforms, Status> {
        let mut forms = Vec::with_capacity(self.table.samples.len());
        for (sample, &slot) in self.table.samples.iter().zip(&self.old_slots) {
            control.checkpoint()?;
            let i = slot.ok_or_else(|| Status::error("MISSING_SAMPLE", &sample.id))?;
            let mut delta = self.previous_delta(binding, width, i);
            for (x, d) in delta.values.iter_mut().zip(&offset.values) {
                *x -= d;
            }
            if offset.colors != 0 {
                delta.colors = offset.colors;
            }
            if sample.id == self.table.base_sample_id {
                delta.values.fill(0.);
            }
            if delta.values.iter().any(|v| !v.is_finite()) {
                return Err(Status::error("NON_FINITE", &binding.id));
            }
            forms.push((sample.id.clone(), delta));
        }
        Ok(deltas::unpack(binding.target_kind, forms))
    }
}
