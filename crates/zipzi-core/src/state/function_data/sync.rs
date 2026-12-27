//! Keep local call inputs in step with edits made through the ordinary
//! binding and motion APIs. Publish both sides in the same frozen snapshot.
use super::*;

fn check_group_writes(
    program: &FunctionProgram,
    readers: &OutputReaders<'_>,
    old: &PropertyFunction,
    new: &PropertyFunction,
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
    let root = &program.instances()[CHARACTER_INSTANCE];
    let edges = old.ports.group_edges(&old.application);
    for (e, app) in &edges {
        let port = &e.output_id;
        let Some(next) = new.definition.outputs.get(port) else {
            continue;
        };
        if !layout && old.definition.outputs.get(port) == Some(next) {
            continue;
        }
        let uses = readers.consumers(id, Some(port));
        // A layout edit on an ordinary group already includes every
        // member, including both destinations of a uniform scale. A value
        // edit still requires an explicit review for any shared output.
        if layout && uses.len() > 1 {
            let local = edges
                .iter()
                .filter(|(edge, _)| edge.output_id == *port)
                .map(|(_, app)| &app.target)
                .collect::<Vec<_>>();
            if uses.len()==local.len() && uses.iter().all(|r| matches!(r,
                Reader::Application { instance: CHARACTER_INSTANCE,application }
                    if root.applications.iter().any(|a|a.id==*application && local.contains(&&a.target))
            )) {
                continue;
            }
            return Err(shared());
        }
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

impl DocumentState {
    // A draft can connect or disconnect a reader before an ordinary write.
    // Check the compiled candidate, including when the base had no program.
    pub(in crate::state) fn check_table_writes(
        &self,
        base: &DocumentState,
        writes: &WriteSet,
        admitted: &HashMap<String, Arc<PropertyFunction>>,
    ) -> Result<(), Status> {
        let Some(program) = self.function_program() else {
            return Ok(());
        };
        let mut readers = None;
        for write in &writes.records {
            if !matches!(
                write.domain,
                RecordDomain::Binding | RecordDomain::SceneBinding
            ) {
                continue;
            }
            let id = &write.id;
            // A graph command already checked its reader set. Compare any
            // subsequent ordinary edits with that admitted version.
            let old = admitted
                .get(id)
                .map(Arc::as_ref)
                .or_else(|| base.property_table(id));
            if let (Some(old), Some(new)) = (old, self.property_table(id)) {
                if old.definition != new.definition {
                    let index = readers.get_or_insert_with(|| program.output_readers());
                    check_group_writes(program, index, old, new)?;
                }
            }
        }
        Ok(())
    }
}

impl Content {
    pub(in crate::state) fn sync_function_inputs(
        &mut self,
        base: &DocumentState,
        writes: &mut WriteSet,
        admitted: &HashMap<String, Arc<PropertyFunction>>,
    ) -> Result<(), Status> {
        if self.function_wiring.roots.is_empty() && base.function_program().is_none() {
            return Ok(());
        }
        self.release_deleted_properties(base, writes)?;
        for write in &writes.records {
            if write.change != RecordChange::Replaced
                && !(admitted.contains_key(&write.id) && write.change != RecordChange::Deleted)
            {
                continue;
            }
            let id = &write.id;
            let changed = match write.domain {
                RecordDomain::Binding | RecordDomain::SceneBinding => {
                    self.sync_projected_grid(base, id, admitted.get(id).map(Arc::as_ref))?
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

    // Delete just the edges owned by the removed targets. Another export,
    // application, argument or weight can still need the same producer.
    fn release_deleted_properties(
        &mut self,
        base: &DocumentState,
        writes: &mut WriteSet,
    ) -> Result<(), Status> {
        let Some(root) = self.function_wiring.roots.get(CHARACTER_INSTANCE) else {
            return Ok(());
        };
        let deleted: BTreeSet<_> = writes
            .records()
            .iter()
            .filter(|w| w.change == RecordChange::Deleted)
            .map(|w| w.id.as_str())
            .collect();
        if deleted.is_empty() {
            return Ok(());
        }
        let mut remove = BTreeSet::new();
        for a in root.applications.values() {
            match &a.target {
                Target::MeshDomain { mesh_id }
                    if deleted.contains(mesh_id.as_str()) || deleted.contains(a.id.as_str()) => {}
                Target::ShapeDomain { target, .. }
                    if deleted.contains(target.as_str()) || deleted.contains(a.id.as_str()) => {}
                Target::Property { key, .. }
                    if key.object().is_some_and(|id| deleted.contains(id)) => {}
                _ if a.target.table_property().is_some() => {
                    let key = a.target.table_property().unwrap();
                    let Some(group) = base.property_group(key) else {
                        continue;
                    };
                    let id = &group.application.id;
                    if !deleted.contains(id.as_str()) {
                        continue;
                    }
                    let Some(domain) = root.applications.values().find(|app| app.id == *id) else {
                        continue;
                    };
                    let Some(p) = base.function_program() else {
                        continue;
                    };
                    if p.shared_output_ports(CHARACTER_INSTANCE, &domain.output_id, &a.output_id)?
                        .is_none()
                    {
                        continue;
                    }
                }
                _ => continue,
            }
            remove.insert(a.id.clone());
        }
        if remove.is_empty() {
            return Ok(());
        }
        let wiring = Arc::make_mut(&mut self.function_wiring);
        let root = wiring.roots.get_mut(CHARACTER_INSTANCE).unwrap();
        let mut outputs = BTreeSet::new();
        let mut released = BTreeSet::new();
        let weight = |a: &Application| match a.weight() {
            Some(Argument::Output { call_id, .. }) => Some(call_id.clone()),
            _ => None,
        };
        root.projected.retain(|id, _| !remove.contains(id));
        root.applications.retain(|_, a| {
            if !remove.contains(&a.id) {
                return true;
            }
            outputs.insert(a.output_id.clone());
            released.extend(weight(a));
            false
        });
        for a in root.applications.values() {
            outputs.remove(&a.output_id);
        }
        root.outputs.retain(|_, e| {
            if !outputs.contains(&e.id) {
                return true;
            }
            released.insert(e.call_id.clone());
            false
        });
        for e in root.outputs.values() {
            released.remove(&e.call_id);
        }
        for call in root.applications.values().filter_map(weight) {
            released.remove(&call);
        }
        for call in root.calls.values() {
            for arg in call.arguments.values() {
                if let Argument::Output { call_id, .. } = arg {
                    released.remove(call_id);
                }
            }
        }
        root.calls.retain(|_, c| !released.contains(&c.id));
        if root.calls.is_empty() && root.outputs.is_empty() && root.applications.is_empty() {
            wiring.roots.remove(CHARACTER_INSTANCE);
        }
        writes.roots.insert(RootDomain::Functions);
        Ok(())
    }

    fn sync_projected_grid(
        &mut self,
        base: &DocumentState,
        id: &str,
        admitted: Option<&PropertyFunction>,
    ) -> Result<bool, Status> {
        let Some(root) = self
            .function_wiring
            .roots
            .get(CHARACTER_INSTANCE)
            .filter(|r| r.projected.contains_key(id))
        else {
            return Ok(false);
        };
        let invalid = || Status::error("FUNCTION_SOURCE_REQUIRED", id);
        let before = admitted
            .or_else(|| base.property_table(id))
            .ok_or_else(invalid)?;
        let grid = self
            .bindings
            .get(id)
            .and_then(FunctionRecord::source)
            .or_else(|| match self.scene_bindings.get(id)?.source()? {
                SceneFunction::Properties(f) => Some(f),
                _ => None,
            })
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
