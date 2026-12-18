//! Keep local call inputs in step with edits made through the ordinary
//! binding and motion APIs. Publish both sides in the same frozen snapshot.
use super::*;

fn check_group_writes(
    program: &FunctionProgram,
    readers: &OutputReaders<'_>,
    old: &MeshFunction,
    new: &MeshFunction,
) -> Result<(), Status> {
    let id = &old.call.function_id;
    let layout = old.definition.axes != new.definition.axes;
    let shared = || Status::error("SHARED_FUNCTION_SOURCE", id);
    if layout
        && !readers.private_to(
            id,
            SampleTable::DOMAIN,
            CHARACTER_INSTANCE,
            &old.application.id,
        )
    {
        return Err(shared());
    }
    let Target::MeshDomain { mesh_id } = &old.application.target else {
        unreachable!()
    };
    let root = &program.instances()[CHARACTER_INSTANCE];
    for (e, app) in old.ports.edges(&old.application.id, mesh_id) {
        let port = &e.output_id;
        let Some(next) = new.definition.outputs.get(port) else {
            continue;
        };
        if !layout && old.definition.outputs.get(port) == Some(next) {
            continue;
        }
        let uses = readers.consumers(id, Some(port));
        let [Reader::Application {
            instance: CHARACTER_INSTANCE,
            application,
        }] = uses.as_slice()
        else {
            return Err(shared());
        };
        if !readers.private_to(id, port, CHARACTER_INSTANCE, application)
            || !root
                .applications
                .iter()
                .any(|a| a.id == *application && a.target == app.target)
        {
            return Err(shared());
        }
    }
    if layout
        && old.definition.outputs.keys().any(|port| {
            !old.ports.0.values().any(|p| p == port) && !readers.direct(id, port).is_empty()
        })
    {
        return Err(shared());
    }
    Ok(())
}

impl Content {
    pub(in crate::state) fn sync_function_inputs(
        &mut self,
        base: &DocumentState,
        writes: &mut WriteSet,
        admitted: &HashMap<String, Arc<MeshFunction>>,
    ) -> Result<(), Status> {
        if self.function_wiring.roots.is_empty() {
            return Ok(());
        }
        let mut readers = None;
        for write in &writes.records {
            if write.change != RecordChange::Replaced {
                continue;
            }
            let id = &write.id;
            let changed = match write.domain {
                RecordDomain::Binding => {
                    // Canonical groups alone cannot share. A graph with additional
                    // edges can consume a single port or the whole layout.
                    if let (Some(program), Some(old), Some(new)) = (
                        base.function_program(),
                        base.mesh_shape(id),
                        self.bindings.get(id).and_then(FunctionRecord::source),
                    ) {
                        let index = readers.get_or_insert_with(|| program.output_readers());
                        // Application-scoped edits already checked their readers
                        // against the candidate. Only recheck subsequent grid writes.
                        let checked = admitted.get(id).map_or(old, Arc::as_ref);
                        check_group_writes(program, index, checked, new)?;
                    }
                    self.sync_projected_grid(base, id)?
                }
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
        let program = base.function_program().ok_or_else(invalid)?;
        let instance = &program.instances()[CHARACTER_INSTANCE];
        let (path, leaf, _) =
            program.output_source(&instance.function_id, &application.output_id)?;
        if leaf != grid.call.function_id || path.len() < 2 {
            return Err(invalid());
        }
        let mut parent = owner;
        let mut ancestors = Vec::new();
        for step in &path[1..] {
            ancestors.push(parent);
            let Some(FunctionDef::Composite(c)) = program.definition(&parent.function_id) else {
                return Err(invalid());
            };
            parent = c
                .calls
                .iter()
                .find(|call| call.id == *step)
                .ok_or_else(invalid)?;
        }
        let mut arguments = BTreeMap::new();
        for (axis, arg) in &grid.call.arguments {
            // Preserve explicit local aliases. For a new axis, invert the
            // projection one edge at a time, requiring an unambiguous input.
            let mut local = arg.clone();
            if before.call.arguments.get(axis) == Some(arg) {
                local = parent.arguments.get(axis).ok_or_else(invalid)?.clone();
            } else {
                for call in &ancestors {
                    let mut ports = call.arguments.iter().filter(|(_, v)| **v == local);
                    let (port, _) = ports.next().ok_or_else(invalid)?;
                    if ports.next().is_some() || local.input().is_none() {
                        return Err(invalid());
                    }
                    local = Argument::Input(port.clone());
                }
            }
            arguments.insert(axis.clone(), local);
        }
        let body = Arc::make_mut(&mut self.function_library)
            .get_mut(&ancestors.last().unwrap().function_id)
            .ok_or_else(invalid)?;
        let FunctionDef::Composite(child) = Arc::make_mut(body) else {
            return Err(invalid());
        };
        let call = child
            .calls
            .iter_mut()
            .find(|c| c.id == parent.id && c.function_id == leaf)
            .ok_or_else(invalid)?;
        call.arguments = arguments;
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
