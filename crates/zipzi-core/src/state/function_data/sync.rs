//! Keep local call inputs in step with edits made through the ordinary
//! binding and motion APIs. Publish both sides in the same frozen snapshot.
use super::*;

impl Content {
    pub(in crate::state) fn sync_function_inputs(
        &mut self,
        base: &DocumentState,
        writes: &mut WriteSet,
    ) -> Result<(), Status> {
        if self.function_wiring.roots.is_empty() {
            return Ok(());
        }
        for write in &writes.records {
            if write.change != RecordChange::Replaced {
                continue;
            }
            let id = &write.id;
            let changed = match write.domain {
                RecordDomain::Binding => self.sync_projected_grid(base, id)?,
                RecordDomain::Motion => self.sync_motion_time(base, id),
                _ => false,
            };
            if changed {
                writes.roots.insert(RootDomain::Functions);
            }
        }
        Ok(())
    }

    fn sync_projected_grid(&mut self, base: &DocumentState, id: &str) -> Result<bool, Status> {
        let Some(root) = self
            .function_wiring
            .roots
            .get(CHARACTER_INSTANCE)
            .filter(|r| r.projected.contains_key(id))
        else {
            return Ok(false);
        };
        let invalid = || Status::error("FUNCTION_SOURCE_REQUIRED", id);
        let before = base.mesh_shape(id).ok_or_else(invalid)?;
        let grid = self
            .bindings
            .get(id)
            .and_then(FunctionRecord::source)
            .ok_or_else(invalid)?;
        if grid.application != before.application {
            return Err(invalid());
        }
        if grid.call == before.call {
            return Ok(false);
        }
        let application = root
            .applications
            .values()
            .find(|a| a.id == id)
            .ok_or_else(invalid)?;
        let output = root
            .outputs
            .values()
            .find(|e| e.id == application.output_id)
            .ok_or_else(invalid)?;
        let owner = root
            .calls
            .values()
            .find(|c| c.id == output.call_id)
            .ok_or_else(invalid)?;
        if owner.function_id == grid.call.function_id {
            let owner_id = owner.id.clone();
            let root = Arc::make_mut(&mut self.function_wiring)
                .roots
                .get_mut(CHARACTER_INSTANCE)
                .unwrap();
            let call = root.calls.values_mut().find(|c| c.id == owner_id).unwrap();
            call.arguments.clone_from(&grid.call.arguments);
            return Ok(true);
        }
        // A projected axis names a port of the extracted composite. An
        // ordinary rebind cannot invent ports or overwrite explicit mappings.
        for (axis, arg) in &grid.call.arguments {
            if before.call.arguments.get(axis) != Some(arg) {
                let port = arg.input().ok_or_else(invalid)?;
                if owner.arguments.get(port).and_then(Argument::input) != Some(port) {
                    return Err(invalid());
                }
            }
        }
        let body = Arc::make_mut(&mut self.function_library)
            .get_mut(&owner.function_id)
            .ok_or_else(invalid)?;
        let FunctionDef::Composite(child) = Arc::make_mut(body) else {
            return Err(invalid());
        };
        let call = child
            .calls
            .iter_mut()
            .find(|c| c.id == id && c.function_id == grid.call.function_id)
            .ok_or_else(invalid)?;
        call.arguments.clone_from(&grid.call.arguments);
        Ok(true)
    }

    fn sync_motion_time(&mut self, base: &DocumentState, id: &str) -> bool {
        let Some(root) = self.function_wiring.roots.get(id) else {
            return false;
        };
        let (Some(old), Some(new)) = (
            base.motion_source(id),
            self.motions.get(id).and_then(FunctionRecord::source),
        ) else {
            return false;
        };
        if old.time.domain == new.time.domain {
            return false;
        }
        let producers: BTreeSet<_> = root
            .calls
            .values()
            .flat_map(edit::argument_sources)
            .collect();
        let mut changed = false;
        for call in root
            .calls
            .values()
            .filter(|c| producers.contains(c.id.as_str()))
        {
            let Some(FunctionDef::Curve(curve)) = self
                .function_library
                .get(&call.function_id)
                .map(AsRef::as_ref)
            else {
                continue;
            };
            let Some(CurveSignature {
                domain: Domain::Seconds { .. },
                output,
            }) = curve.signature
            else {
                continue;
            };
            if call
                .arguments
                .get(&curve.input_id)
                .and_then(Argument::input)
                != Some(&new.time.id)
                || base
                    .function_program()
                    .is_some_and(|p| p.caller_count(&call.function_id) > 1)
            {
                continue;
            }
            // Keep existing keys when the playback window is shortened.
            // The parent clock still limits the sampling position.
            let mut domain = new.time.domain;
            if let Domain::Seconds { duration, .. } = &mut domain {
                let last = curve
                    .segments
                    .last()
                    .map_or(curve.initial.time, |s| s.end.time);
                *duration = duration.max(last);
            }
            let signature = Some(CurveSignature { domain, output });
            if curve.signature != signature {
                let body = Arc::make_mut(&mut self.function_library)
                    .get_mut(&call.function_id)
                    .unwrap();
                let FunctionDef::Curve(curve) = Arc::make_mut(body) else {
                    unreachable!()
                };
                curve.signature = signature;
                changed = true;
            }
        }
        changed
    }
}
