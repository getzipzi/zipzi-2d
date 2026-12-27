//! Ordinary authoring records remain the sole owners of direct tracks and
//! bindings. The rest of each root lives here, with positions for interleaving.
//! Reassembly restores one ordinary FunctionGraph, including dormant bodies.
use super::*;
use std::collections::HashSet;

pub type FunctionCatalog = BTreeMap<String, FunctionTemplate>;

/// Display metadata and the explicit target choices to offer on a new call.
/// Existing calls keep their own instance applications.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionTemplate {
    pub name: String,
    /// Optional display labels keyed by stable export ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub output_names: BTreeMap<String, String>,
    pub applications: Vec<Application>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FunctionWiring {
    pub(in crate::state) roots: BTreeMap<String, RootWiring>,
    pub mix_modes: BTreeMap<String, BTreeMap<String, MixMode>>,
    pub catalog: FunctionCatalog,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::state) struct RootWiring {
    /// Binding ID to owning grid. Only direct authoring access is projected.
    pub projected: BTreeMap<String, String>,
    pub calls: BTreeMap<usize, Call>,
    pub outputs: BTreeMap<usize, Export>,
    pub applications: BTreeMap<usize, Application>,
}

impl FunctionWiring {
    pub(crate) fn mapped_outputs(&self, motion: &str) -> impl Iterator<Item = &Application> {
        self.roots
            .get(motion)
            .into_iter()
            .flat_map(|root| root.applications.values())
    }
}

impl RootWiring {
    /// An additional export, argument or weight can read a direct call's
    /// result without adding a second call to the underlying definition.
    pub(in crate::state) fn output_sources(&self) -> impl Iterator<Item = &str> {
        let arguments = self.calls.values().flat_map(|c| c.arguments.values());
        let weights = self.applications.values().filter_map(Application::weight);
        self.outputs.values().map(|o| o.call_id.as_str()).chain(
            arguments.chain(weights).filter_map(|arg| match arg {
                Argument::Output { call_id, .. } => Some(call_id.as_str()),
                _ => None,
            }),
        )
    }
}

fn extract<T>(all: &mut Vec<T>, is_extra: impl Fn(&T) -> bool) -> BTreeMap<usize, T> {
    let mut extra = BTreeMap::new();
    for (i, v) in std::mem::take(all).into_iter().enumerate() {
        if is_extra(&v) {
            extra.insert(i, v);
        } else {
            all.push(v);
        }
    }
    extra
}

fn combine<T: Clone>(direct: &mut Vec<T>, extra: &BTreeMap<usize, T>) {
    if extra.is_empty() {
        return;
    }
    let mut native = std::mem::take(direct).into_iter();
    direct.reserve(native.len() + extra.len());
    for (&index, v) in extra {
        direct.extend(native.by_ref().take(index.saturating_sub(direct.len())));
        direct.push(v.clone());
    }
    direct.extend(native);
}

/// Split already replaced non-canonical routes with their authoring projection.
/// Peel off only approved projections, leaving every unrelated record comparable.
fn take_editable_tables(
    graph: &mut FunctionGraph,
    mut memberships: BTreeMap<String, PropertyPorts>,
    allowed: &BTreeSet<String>,
) -> Result<BTreeMap<String, PropertyFunction>, Status> {
    if allowed.is_empty() {
        return Ok(BTreeMap::new());
    }
    let root = graph
        .instances
        .get_mut(CHARACTER_INSTANCE)
        .ok_or_else(|| Status::error("MISSING_INSTANCE", CHARACTER_INSTANCE))?;
    let Some(FunctionDef::Composite(c)) = graph.functions.get_mut(&root.function_id) else {
        return Err(Status::error("MISSING_COMPOSITE", &root.function_id));
    };
    let admitted = |id: &String| allowed.contains(id) && memberships.contains_key(id);
    let mut calls: HashMap<_, _> = extract(&mut c.calls, |c| admitted(&c.id))
        .into_values()
        .map(|c| (c.id.clone(), c))
        .collect();
    let mut exports: HashMap<_, _> = extract(&mut c.outputs, |e| admitted(&e.id))
        .into_values()
        .map(|e| (e.id.clone(), e))
        .collect();
    let apps = extract(&mut root.applications, |a| admitted(&a.id));
    let mut tables = BTreeMap::new();
    for application in apps.into_values() {
        let id = &application.id;
        let invalid = || Status::error("FUNCTION_SOURCE_REQUIRED", id);
        let call = calls.remove(id).ok_or_else(invalid)?;
        let export = exports.remove(&application.output_id).ok_or_else(invalid)?;
        if export.call_id != *id || export.output_id != SampleTable::DOMAIN {
            return Err(invalid());
        }
        let Some(FunctionDef::Table(definition)) = graph.functions.get(&call.function_id) else {
            return Err(invalid());
        };
        let ports = memberships.remove(id).ok_or_else(invalid)?;
        tables.insert(
            id.clone(),
            PropertyFunction {
                call,
                application,
                definition: definition.clone(),
                ports,
            },
        );
    }
    if !calls.is_empty() || !exports.is_empty() || memberships.keys().any(|id| allowed.contains(id))
    {
        return Err(Status::error(
            "FUNCTION_SOURCE_REQUIRED",
            "Incomplete property group",
        ));
    }
    Ok(tables)
}

impl FunctionWiring {
    pub(super) fn split(
        data: &mut FunctionData,
    ) -> Result<(Self, BTreeMap<String, PropertyPorts>), Status> {
        let mut result = Self {
            catalog: std::mem::take(&mut data.catalog),
            ..Default::default()
        };
        let mut memberships = BTreeMap::new();
        let graph = &mut data.function_graph;
        for id in std::iter::once(&data.character_instance).chain(&data.motion_instances) {
            let Some(instance) = graph.instances.get(id) else {
                return Err(Status::error("MISSING_INSTANCE", id));
            };
            let owner = &instance.function_id;
            let Some(FunctionDef::Composite(c)) = graph.functions.get(owner) else {
                return Err(Status::error("MISSING_COMPOSITE", owner));
            };
            let props = data.motion_properties.get(id);
            let mut ids: HashSet<_> = c
                .calls
                .iter()
                .filter(|call| {
                    let body = graph.functions.get(&call.function_id);
                    if id == &data.character_instance {
                        matches!(
                            body,
                            Some(
                                FunctionDef::Composite(_)
                                    | FunctionDef::Table(_)
                                    | FunctionDef::ScalarOp(_)
                                    | FunctionDef::Steps(_)
                                    | FunctionDef::Curve(_)
                                    | FunctionDef::Timeline(_)
                            )
                        )
                    } else {
                        !props.is_some_and(|p| p.track_properties.contains_key(&call.id))
                            && !matches!(body, Some(FunctionDef::Timeline(Timeline::Events(_))))
                    }
                })
                .map(|call| call.id.clone())
                .collect();
            let mut native = BTreeMap::new();
            let mut projected = BTreeMap::new();
            let mut direct_members = HashSet::new();
            if id == &data.character_instance {
                let mut groups = property_groups(graph, instance)?;
                let positions: std::collections::HashMap<_, _> = c
                    .outputs
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (e.id.as_str(), i))
                    .collect();
                let mut index = 0;
                for (ai, app) in instance.applications.iter().enumerate() {
                    if !matches!(
                        app.target,
                        Target::MeshDomain { .. } | Target::ShapeDomain { .. }
                    ) {
                        continue;
                    };
                    let route = groups
                        .remove(&app.id)
                        .ok_or_else(|| Status::error("MISSING_APPLICATION", &app.id))?;
                    let oi = positions[app.output_id.as_str()];
                    let mut grid = route.path.last().unwrap().to_owned().clone();
                    let canonical = route.path.len() == 1
                        && grid.id == app.id
                        && app.output_id == app.id
                        && route.ports.group_edges(app).into_iter().enumerate().all(
                            |(i, (e, a))| {
                                c.outputs.get(oi + 1 + i) == Some(&e)
                                    && instance.applications.get(ai + 1 + i) == Some(&a)
                            },
                        );
                    if canonical {
                        ids.remove(&grid.id);
                        direct_members
                            .extend(route.ports.group_edges(app).into_iter().map(|(e, _)| e.id));
                    } else {
                        // The original edges remain at their positions in the wiring.
                        // A private authoring projection only carries resolved input IDs.
                        for arg in grid.arguments.values_mut() {
                            for parent in route.path.iter().rev().skip(1) {
                                let Some(input) = arg.input() else { break };
                                let next = parent
                                    .arguments
                                    .get(input)
                                    .ok_or_else(|| Status::error("INVALID_GRID_INPUT", &grid.id))?;
                                if next.input().is_none() {
                                    // Mesh evaluates its forwarded inputs from the graph.
                                    // A scene binding is evaluated from the resolved axes.
                                    if matches!(app.target, Target::ShapeDomain { .. }) {
                                        return Err(Status::error(
                                            "INVALID_GRID_INPUT",
                                            format!(
                                                "{} / {input}: expected a parameter input",
                                                app.id
                                            ),
                                        ));
                                    }
                                    break;
                                }
                                *arg = next.clone();
                            }
                            if arg
                                .input()
                                .is_none_or(|i| !instance.drivers.contains_key(i))
                            {
                                return Err(Status::error("INVALID_GRID_INPUT", &grid.id));
                            }
                        }
                        grid.id = app.id.clone();
                        let mut local = app.clone();
                        local.output_id = app.id.clone();
                        projected.insert(grid.id.clone(), grid.function_id.clone());
                        native.insert(
                            index,
                            (
                                grid,
                                Export {
                                    id: app.id.clone(),
                                    call_id: app.id.clone(),
                                    output_id: SampleTable::DOMAIN.into(),
                                },
                                local,
                            ),
                        );
                    }
                    memberships.insert(app.id.clone(), route.ports);
                    index += 1;
                }
            }
            let owner = owner.clone();
            let instance = graph.instances.get_mut(id).unwrap();
            for axis in instance.mix_modes.keys() {
                let valid = if id == &data.character_instance {
                    matches!(instance.drivers.get(axis), Some(Driver::Control { .. }))
                } else {
                    axis == "time"
                        && matches!(instance.drivers.get(axis), Some(Driver::Clock { .. }))
                };
                if !valid {
                    return Err(Status::error("INVALID_MIX_SOURCE", axis));
                }
            }
            if !instance.mix_modes.is_empty() {
                result
                    .mix_modes
                    .insert(id.clone(), std::mem::take(&mut instance.mix_modes));
            }
            let Some(FunctionDef::Composite(c)) = graph.functions.get_mut(&owner) else {
                unreachable!()
            };
            let calls = extract(&mut c.calls, |call| ids.contains(&call.id));
            let outputs = extract(&mut c.outputs, |e| {
                ids.contains(&e.call_id) || (e.id != e.call_id && !direct_members.contains(&e.id))
            });
            let exported: HashSet<_> = outputs.values().map(|e| &e.id).collect();
            let applications = extract(&mut instance.applications, |a| {
                exported.contains(&a.output_id)
            });
            c.outputs.retain(|e| !direct_members.contains(&e.id));
            instance
                .applications
                .retain(|a| !direct_members.contains(&a.id));
            for (index, (grid, export, app)) in native {
                if index
                    > c.calls
                        .len()
                        .min(c.outputs.len())
                        .min(instance.applications.len())
                {
                    return Err(Status::error("INVALID_FUNCTION_LAYOUT", &grid.id));
                }
                c.calls.insert(index, grid);
                c.outputs.insert(index, export);
                instance.applications.insert(index, app);
            }
            if !calls.is_empty() || !outputs.is_empty() || !applications.is_empty() {
                result.roots.insert(
                    id.clone(),
                    RootWiring {
                        projected,
                        calls,
                        outputs,
                        applications,
                    },
                );
            }
            // The projection below may only read direct control connections.
            if c.calls
                .iter()
                .flat_map(|call| call.arguments.values())
                .any(|arg| arg.input().is_none())
            {
                return Err(Status::error("FUNCTION_SOURCE_REQUIRED", owner));
            }
        }
        Ok((result, memberships))
    }

    pub(super) fn merge(&self, graph: &mut FunctionGraph) -> Result<(), Status> {
        for (id, modes) in &self.mix_modes {
            let instance = graph
                .instances
                .get_mut(id)
                .ok_or_else(|| Status::error("MISSING_INSTANCE", id))?;
            instance.mix_modes.clone_from(modes);
        }
        for (id, wiring) in &self.roots {
            let instance = graph
                .instances
                .get_mut(id)
                .ok_or_else(|| Status::error("FUNCTION_IN_USE", id))?;
            let Some(FunctionDef::Composite(root)) = graph.functions.get_mut(&instance.function_id)
            else {
                return Err(Status::error("MISSING_COMPOSITE", &instance.function_id));
            };
            if !wiring.projected.is_empty() {
                for (binding, source) in &wiring.projected {
                    if !root
                        .calls
                        .iter()
                        .any(|a| a.id == *binding && a.function_id == *source)
                    {
                        return Err(Status::error("FUNCTION_IN_USE", binding));
                    }
                }
                root.calls.retain(|a| !wiring.projected.contains_key(&a.id));
                root.outputs
                    .retain(|e| !wiring.projected.contains_key(&e.id));
                instance
                    .applications
                    .retain(|a| !wiring.projected.contains_key(&a.id));
            }
            combine(&mut root.calls, &wiring.calls);
            combine(&mut root.outputs, &wiring.outputs);
            combine(&mut instance.applications, &wiring.applications);
        }
        Ok(())
    }
}

impl DocumentState {
    pub fn function_catalog(&self) -> &FunctionCatalog {
        &self.content.function_wiring.catalog
    }
    pub fn function_program(&self) -> Option<&FunctionProgram> {
        self.content.program.as_deref()
    }
    /// Apply character contributions once, before the host steps physics.
    pub fn apply_character_controls(
        &self,
        values: &mut Arguments,
    ) -> Result<Option<Arc<ControlFrame>>, Status> {
        self.function_program()
            .filter(|p| p.drives_controls())
            .map(|program| program.apply_controls(values).map(Arc::new))
            .transpose()
    }

    pub fn function_definition(&self, id: &str) -> Option<&FunctionDef> {
        self.content.function_library.get(id).map(AsRef::as_ref)
    }
    /// Some ordinary tables have explicit forwarding edges to keep the
    /// application's ID and order stable after isolating or rejoining a
    /// column. Its resolved input mapping already lives on the binding.
    /// Consumers of that projection must not apply the output again.
    pub fn is_ordinary_scene_application(&self, app: &Application) -> bool {
        match &app.target {
            Target::ShapeDomain { .. } => self.property_table(&app.id).is_some(),
            target => target.table_property().is_some_and(|key| {
                key.shape_field().is_some() && self.binding_for_property(key).is_some()
            }),
        }
    }

    pub fn function_applications(&self, instance: &str) -> impl Iterator<Item = &Application> {
        self.content
            .function_wiring
            .roots
            .get(instance)
            .into_iter()
            .flat_map(|s| s.applications.values())
    }
    pub fn function_calls(&self, instance: &str) -> impl Iterator<Item = &Call> {
        self.content
            .function_wiring
            .roots
            .get(instance)
            .into_iter()
            .flat_map(|s| s.calls.values())
    }

    /// Query an ordinary document without storing a redundant program on it.
    pub fn function_snapshot(&self) -> Result<Arc<FunctionProgram>, Status> {
        if self.expression_order().is_empty()
            && self.physics_binding().is_none()
            && self.pose_binding().is_none()
            && self.breath_preview_parameters().is_empty()
            && self.cursor_bindings().is_empty()
            && self.effects().next().is_none()
            && !self.has_solver_calls()
        {
            if let Some(p) = &self.content.program {
                return Ok(p.clone());
            }
        }
        let mut data = self.function_data()?;
        self.append_stages(&mut data.function_graph, false)?;
        self.compile_data(data).map(Arc::new)
    }

    // User-supplied function IDs can overlap derived stage names. Check
    // actual registrations, so unused names stay legal on old projects.
    pub(in crate::state) fn check_stage_names(&self) -> Result<(), Status> {
        let library = &self.content.function_library;
        use std::ops::Bound::{Included, Unbounded};
        if !library.is_empty()
            && [
                "expression/",
                "physics/",
                "pose/",
                "interactive/",
                "effect/",
                "rig/",
            ]
            .into_iter()
            .any(|prefix| {
                library
                    .range::<str, _>((Included(prefix), Unbounded))
                    .next()
                    .is_some_and(|(id, _)| id.starts_with(prefix))
            })
        {
            let mut stages = FunctionGraph::default();
            self.append_stages(&mut stages, false)?;
            if let Some(id) = stages.functions.keys().find(|id| library.contains_key(*id)) {
                return Err(Status::error("CONFLICTING_FUNCTION", id));
            }
        }
        Ok(())
    }

    /// Authored roots only. Conventional preview targets and the automatic
    /// blink view of EyeBlink are derived when the session opens.
    pub fn native_stage_graph(&self) -> Result<FunctionGraph, Status> {
        let mut graph = FunctionGraph::default();
        self.append_stages(&mut graph, true)?;
        Ok(graph)
    }
    fn append_stages(&self, graph: &mut FunctionGraph, storage: bool) -> Result<(), Status> {
        for id in self.expression_order() {
            self.expression_function(id).unwrap().append_graph(graph)?;
        }
        self.append_physics(graph)?;
        self.append_pose(graph)?;
        self.append_interactive(graph, storage)?;
        self.append_effects(graph, storage)?;
        self.append_solvers(graph)
    }

    fn compile_data(&self, mut data: FunctionData) -> Result<FunctionProgram, Status> {
        if let Some(rig) = self.rig() {
            crate::function::bind_slider_calls(&mut data.function_graph, &rig.constraints)?;
        }
        let ranges = data
            .motion_properties
            .iter()
            .filter_map(|(id, props)| {
                let instance = data.function_graph.instances.get(id)?;
                Some((
                    instance.function_id.clone(),
                    props.meta_extensions.source_key_range()?,
                ))
            })
            .collect::<Vec<_>>();
        FunctionProgram::compile_with_ranges(
            Arc::new(data.function_graph),
            &ranges.iter().map(|(k, v)| (k.as_str(), *v)).collect(),
            self.function_program(),
        )
    }

    // A private motion has no extra applications and cannot be consumed
    // by another composite, a catalog call, or a solver. Changing only its
    // private timeline values cannot affect expression or locked graph outputs.
    // The scoped motion validator already checked IDs, bindings and vertex data.
    pub(in crate::state) fn update_private_timelines(&mut self, prior: &Content, id: &str) -> bool {
        let Some(program) = &prior.program else {
            return false;
        };
        let Some((a, b)) = prior
            .motions
            .get(id)
            .and_then(|m| m.source())
            .zip(self.motion_source(id))
        else {
            return false;
        };
        if self.content.has_linked_curves
            || self.content.function_wiring.roots.contains_key(id)
            || self.function_catalog().contains_key(&a.function_id)
            || program.caller_count(&a.function_id) != 0
            || a.function_id != b.function_id
            || a.time != b.time
            || a.driver != b.driver
            || a.meta_extensions != b.meta_extensions
            || a.event_stream != b.event_stream
            || a.skeletal_binding != b.skeletal_binding
            || a.tracks.iter().len() != b.tracks.iter().len()
        {
            return false;
        }
        let mut changes = BTreeMap::new();
        for (old, new) in a.tracks.iter().zip(b.tracks.iter()) {
            if (old.is_motion_channel() || new.is_motion_channel()) && old != new {
                return false;
            }
            if old.call != new.call || old.application != new.application {
                return false;
            }
            if Arc::ptr_eq(&old.definition, &new.definition) || old.definition == new.definition {
                continue;
            }
            let leaf = &new.call.function_id;
            if program.caller_count(leaf) != 1 || self.content.function_library.contains_key(leaf) {
                return false;
            }
            changes.insert(leaf.clone(), (*new.definition).clone());
        }
        let next = if changes.is_empty() {
            program.clone()
        } else {
            let Some(next) = program.with_numeric_edits(changes) else {
                return false;
            };
            Arc::new(next)
        };
        Arc::make_mut(&mut self.content).program = Some(next);
        true
    }

    /// The ordinary motion validator already checked keys and their ranges.
    /// A changed channel, timing domain, shared curve or graph edge requires
    /// the full scene check. Unrelated motions and shape grids stay untouched.
    pub(in crate::state) fn update_numeric_motion(
        &mut self,
        base: &Self,
        writes: &WriteSet,
    ) -> Option<()> {
        let [w] = writes.records() else { return None };
        if w.domain != RecordDomain::Motion
            || w.change != RecordChange::Replaced
            || writes.root_changed(RootDomain::Functions)
            || self.content.has_linked_curves
        {
            return None;
        }
        let program = base.function_program()?;
        let a = base.motion_source(&w.id)?;
        let b = self.motion_source(&w.id)?;
        if a.function_id != b.function_id
            || a.time != b.time
            || a.driver != b.driver
            || a.meta_extensions != b.meta_extensions
            || a.event_stream != b.event_stream
            || a.tracks.iter().len() != b.tracks.iter().len()
        {
            return None;
        }
        let mut changes = BTreeMap::new();
        if a.skeletal_binding != b.skeletal_binding {
            return None;
        }
        for (old, new) in a.tracks.iter().zip(b.tracks.iter()) {
            if old.key_aliases != new.key_aliases {
                return None;
            }
            if old.call != new.call || old.application != new.application {
                return None;
            }
            if !Arc::ptr_eq(&old.definition, &new.definition) && old.definition != new.definition {
                // Mesh offsets are checked against one target in the
                // private path only. Shared targets need scene validation.
                if matches!(
                    &*new.definition,
                    FunctionDef::Timeline(Timeline::MeshDeform(_))
                ) {
                    return None;
                }
                changes.insert(new.call.function_id.clone(), (*new.definition).clone());
            }
        }
        if !changes.is_empty() {
            let next = program.with_numeric_edits(changes)?;
            Arc::make_mut(&mut self.content).program = Some(Arc::new(next));
        }
        Some(())
    }

    pub(in crate::state) fn prepare_functions(&mut self) -> Result<(), Status> {
        for step in self.content.skeletal_constraints.ordered() {
            if matches!(step.kind, crate::skeleton::ConstraintKind::Function { .. })
                && !self.function_catalog().contains_key(&step.target)
            {
                return Err(Status::error("MISSING_FUNCTION", &step.target));
            }
        }
        // A table used by two ordinary calls still needs the program's
        // reader index, even when all exports use generated member IDs.
        let mut tables = HashSet::new();
        if self.content.function_wiring.roots.is_empty()
            && self
                .binding_order()
                .iter()
                .chain(self.scene_binding_order())
                .filter_map(|id| self.property_table(id))
                .all(|group| tables.insert(&group.call.function_id))
            && self.content.function_wiring.catalog.is_empty()
            && !self.content.function_library.values().any(|d| {
                matches!(
                    &**d,
                    FunctionDef::Composite(_)
                        | FunctionDef::ScalarOp(_)
                        | FunctionDef::Steps(_)
                        | FunctionDef::Table(_)
                        | FunctionDef::Curve(Curve {
                            signature: Some(_),
                            ..
                        })
                )
            })
        {
            Arc::make_mut(&mut self.content).program = None;
            return Ok(());
        }
        let data = self.function_data()?;
        let meshes = self
            .mesh_order()
            .iter()
            .map(|id| self.mesh(id).unwrap().clone())
            .collect::<Vec<_>>();
        let parts = self
            .part_order()
            .iter()
            .map(|id| self.part(id).unwrap().clone())
            .collect::<Vec<_>>();
        let transforms = self
            .transform_order()
            .iter()
            .map(|id| self.transform(id).unwrap().clone())
            .collect::<Vec<_>>();
        data.validate_scene(&meshes, &parts, &transforms, self.rig())?;
        for (id, t) in &data.catalog {
            let Some(FunctionDef::Composite(def)) = data.function_graph.functions.get(id) else {
                return Err(Status::error("MISSING_COMPOSITE", id));
            };
            if t.applications.iter().any(|a| a.weight().is_some())
                || t.output_names.iter().any(|(output, label)| {
                    label.trim().is_empty()
                        || label.contains('\0')
                        || !def.outputs.iter().any(|e| &e.id == output)
                })
                || t.name.trim().is_empty()
                || t.name.contains('\0')
                || t.applications
                    .iter()
                    .any(|app| !def.outputs.iter().any(|e| e.id == app.output_id))
            {
                return Err(Status::error("INVALID_FUNCTION_TEMPLATE", id));
            }
        }
        let program = self.compile_data(data)?;
        let mut discrete = BTreeMap::new();
        let mut priorities = std::collections::HashSet::new();
        for app in self.function_applications(CHARACTER_INSTANCE) {
            if let Some(property) = app.target.selection() {
                let address = property.object();
                let conflict = match property {
                    StepTarget::Sequence { mesh } => {
                        if self.sequence_source(mesh)?.0 != mesh {
                            return Err(Status::error("INVALID_SEQUENCE_SOURCE", mesh));
                        }
                        discrete.insert(address, &app.id).is_some()
                    }
                    StepTarget::Attachment { .. } => discrete.insert(address, &app.id).is_some(),
                    _ => !priorities.insert(address),
                };
                if conflict {
                    return Err(Status::error("BINDING_CONFLICT", address));
                }
                continue;
            }
            if !matches!(
                &app.target,
                Target::MeshDomain { .. } | Target::ShapeDomain { .. } | Target::Property { .. }
            ) {
                return Err(Status::error("UNSUPPORTED_CHARACTER_OUTPUT", &app.id));
            }
            if let Target::MeshDomain { mesh_id } = &app.target {
                let (leaf, _) = program.output_leaf(CHARACTER_INSTANCE, &app.output_id)?;
                if self
                    .mesh_shape_for_target(mesh_id)
                    .is_none_or(|grid| grid.call.function_id != leaf)
                {
                    return Err(Status::error("INCOMPATIBLE_MESH_LAYOUT", mesh_id));
                }
            }
        }
        Arc::make_mut(&mut self.content).program = Some(Arc::new(program));
        Ok(())
    }
}

impl DocumentBuilder {
    /// A forwarded table still exposes its resolved parameter IDs to native
    /// authoring and evaluation. Keep that projection in sync when a parent
    /// call changes an input. The application, columns, formal axes and samples
    /// remain subject to the ordinary graph comparison below.
    fn remap_projected_inputs(
        &self,
        doc: &DocumentState,
        wiring: &FunctionWiring,
        native: &mut FunctionGraph,
        graph: &FunctionGraph,
        updates: &mut BTreeMap<String, PropertyFunction>,
    ) -> Result<(), Status> {
        let Some(root) = wiring.roots.get(CHARACTER_INSTANCE) else {
            return Ok(());
        };
        if root.projected.is_empty() {
            return Ok(());
        }
        let owner = &graph.instances[CHARACTER_INSTANCE].function_id;
        let (Some(FunctionDef::Composite(old)), Some(FunctionDef::Composite(new))) =
            (native.functions.get_mut(owner), graph.functions.get(owner))
        else {
            return Err(Status::error("MISSING_COMPOSITE", owner));
        };
        for (a, b) in old.calls.iter_mut().zip(&new.calls) {
            if a.arguments == b.arguments
                || a.id != b.id
                || a.function_id != b.function_id
                || root.projected.get(&b.id) != Some(&b.function_id)
            {
                continue;
            }
            if a.arguments.keys().ne(b.arguments.keys()) {
                return Err(Status::error("INVALID_GRID_INPUT", &b.id));
            }
            let mut table = doc
                .property_table(&b.id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_BINDING", &b.id))?;
            let target = match &table.application.target {
                Target::MeshDomain { mesh_id } => mesh_id.as_str(),
                Target::ShapeDomain { target, .. } => target.as_str(),
                _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &b.id)),
            };
            self.authoring_unlocked(&b.id)?;
            self.authoring_unlocked(target)?;
            for (formal, from) in &a.arguments {
                let to = &b.arguments[formal];
                if from != to {
                    for input in [from, to] {
                        self.authoring_unlocked(
                            input
                                .input()
                                .ok_or_else(|| Status::error("INVALID_GRID_INPUT", &b.id))?,
                        )?;
                    }
                }
            }
            a.arguments.clone_from(&b.arguments);
            table.call.arguments.clone_from(&b.arguments);
            updates.insert(b.id.clone(), table);
        }
        Ok(())
    }

    /// Replace only free definitions, calls, and applications. A generic edit
    /// cannot bypass ordinary track/key alias, shape or parameter invariants.
    pub fn edit_functions(
        &mut self,
        edit: impl FnOnce(&mut FunctionGraph, &mut FunctionCatalog) -> Result<(), Status>,
    ) -> Result<(), Status> {
        self.edit_graph(&BTreeSet::new(), edit)
    }

    pub(super) fn edit_graph(
        &mut self,
        editable_groups: &BTreeSet<String>,
        edit: impl FnOnce(&mut FunctionGraph, &mut FunctionCatalog) -> Result<(), Status>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let doc = this.preview()?;
            let mut data = doc.function_data()?;
            let mut before = data.clone();
            edit(&mut data.function_graph, &mut data.catalog)?;
            if data == before {
                return Ok(());
            }
            crate::state::mesh_sequence::check_sequence_graph(
                &before.function_graph,
                &data.function_graph,
            )?;
            for (id, instance) in &data.function_graph.instances {
                let old = before.function_graph.instances.get(id);
                for app in &instance.applications {
                    if let Some(StepTarget::Sequence { mesh: attachment }) = app.target.selection()
                    {
                        if old.is_some_and(|prev| prev.applications.iter().any(|a| a == app)) {
                            continue;
                        }
                        let (source, _) = doc.sequence_source(attachment)?;
                        if source != attachment {
                            return Err(Status::error("INVALID_SEQUENCE_SOURCE", attachment));
                        }
                    }
                }
            }
            // Check orphan definitions too. An invalid free body must not
            // first be discovered by Save.
            data.check_ordinary_functions()?;
            let (wiring, memberships) = FunctionWiring::split(&mut data)?;
            let (_, old_memberships) = FunctionWiring::split(&mut before)?;
            if memberships.keys().chain(old_memberships.keys()).any(|id| {
                !editable_groups.contains(id) && memberships.get(id) != old_memberships.get(id)
            }) {
                return Err(Status::error(
                    "FUNCTION_SOURCE_REQUIRED",
                    "Use the owning group command",
                ));
            }
            let mut native = before.function_graph;
            native
                .functions
                .retain(|id, _| !doc.content.function_library.contains_key(id));
            let mut graph = data.function_graph;
            // Only the declared table groups may be inserted, moved or removed.
            // Compare all remaining native calls and applications verbatim.
            let previous = take_editable_tables(&mut native, old_memberships, editable_groups)?;
            let mut updates = take_editable_tables(&mut graph, memberships, editable_groups)?;
            if native.instances != graph.instances {
                return Err(Status::error(
                    "FUNCTION_SOURCE_REQUIRED",
                    "Use the owning instance command",
                ));
            }
            this.remap_projected_inputs(&doc, &wiring, &mut native, &graph, &mut updates)?;
            for (binding, old) in &previous {
                let def = &old.call.function_id;
                if !updates.contains_key(binding) {
                    if !matches!(
                        old.application.target,
                        Target::ShapeDomain { enable: false, .. }
                    ) {
                        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", binding));
                    }
                    this.remove_scene_binding(binding)?;
                    this.edited_tables.remove(binding);
                }
                // A detached table can be retained as a reusable definition.
                if !updates.values().any(|s| s.call.function_id == *def) {
                    native.functions.remove(def);
                }
            }
            for (binding, source) in updates {
                let id = &source.call.function_id;
                if previous.get(&binding) == Some(&source) {
                    continue;
                }
                validate_table(id, &source.definition)?;
                let domain = match &source.application.target {
                    Target::MeshDomain { mesh_id } => {
                        let mesh = doc
                            .mesh(mesh_id)
                            .ok_or_else(|| Status::error("MISSING_MESH", mesh_id))?;
                        for (e, a) in source.ports.edges(&binding, mesh_id) {
                            validate_mesh_column(
                                &source.definition,
                                &e.output_id,
                                &a.target.property_key().unwrap(),
                                mesh,
                            )?;
                        }
                        RecordDomain::Binding
                    }
                    Target::ShapeDomain { .. } => RecordDomain::SceneBinding,
                    _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", binding)),
                };
                native
                    .functions
                    .insert(id.clone(), FunctionDef::Table(source.definition.clone()));
                let source = Arc::new(source);
                this.edited_tables.insert(binding.clone(), source.clone());
                if domain == RecordDomain::Binding {
                    this.content.bindings.insert(
                        binding.clone(),
                        FunctionRecord::Published {
                            source,
                            view: Default::default(),
                        },
                    );
                } else {
                    this.content.scene_bindings.insert(
                        binding.clone(),
                        FunctionRecord::Published {
                            source: Arc::new(SceneFunction::Properties((*source).clone())),
                            view: Default::default(),
                        },
                    );
                }
                this.touched.entry(domain).or_default().insert(binding);
            }
            for (id, expected) in native.functions {
                if graph.functions.remove(&id).as_ref() != Some(&expected) {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", id));
                }
            }
            if wiring.roots.is_empty()
                && wiring.catalog.is_empty()
                && !graph.functions.is_empty()
                && graph
                    .functions
                    .values()
                    .all(|f| !matches!(f, FunctionDef::Composite(_)))
            {
                FunctionProgram::compile(Arc::new(graph.clone()))?;
            }
            let library = graph
                .functions
                .into_iter()
                .map(|(id, def)| {
                    let body = doc
                        .content
                        .function_library
                        .get(&id)
                        .filter(|d| ***d == def)
                        .cloned()
                        .unwrap_or_else(|| Arc::new(def));
                    (id, body)
                })
                .collect();
            this.content.function_library = Arc::new(library);
            this.content.function_wiring = Arc::new(wiring);
            this.roots_touched.insert(RootDomain::Functions);
            Ok(())
        })
    }
}

impl DocumentState {
    /// Sample only the wired outputs of this instance. Direct authored tracks
    /// still use the host's native blend, loop seam and fade implementation.
    pub fn sample_calls(
        &self,
        instance: &str,
        inputs: &Arguments,
    ) -> Result<Vec<(&Application, FunctionSample)>, Status> {
        self.sample_calls_with_controls(instance, inputs, None, |_| true)
    }

    pub fn has_character_model_opacity(&self) -> bool {
        self.function_applications(CHARACTER_INSTANCE).any(|app| {
            matches!(
                app.target,
                Target::Property {
                    key: PropertyKey::ModelOpacity,
                    ..
                }
            )
        })
    }
    pub fn character_model_opacity(
        &self,
        inputs: &Arguments,
        controls: Option<&ControlFrame>,
    ) -> Result<f32, Status> {
        if !self.has_character_model_opacity() {
            return Ok(1.);
        }
        let values =
            self.sample_calls_with_controls(CHARACTER_INSTANCE, inputs, controls, |app| {
                matches!(
                    app.target,
                    Target::Property {
                        key: PropertyKey::ModelOpacity,
                        ..
                    }
                )
            })?;
        Ok(values
            .first()
            .and_then(|(_, s)| s.scalar())
            .unwrap_or(1.)
            .clamp(0., 1.))
    }

    pub(crate) fn sample_calls_with_controls(
        &self,
        instance: &str,
        inputs: &Arguments,
        controls: Option<&ControlFrame>,
        include: impl Fn(&Application) -> bool,
    ) -> Result<Vec<(&Application, FunctionSample)>, Status> {
        let Some(wiring) = self.content.function_wiring.roots.get(instance) else {
            return Ok(Vec::new());
        };
        let program = self
            .function_program()
            .ok_or_else(|| Status::error("MISSING_FUNCTION_PROGRAM", instance))?;
        let root = &program.instances()[instance].function_id;
        let applications = wiring.applications.values().filter(|a| include(a));
        let outputs = applications
            .clone()
            .map(|a| a.output_id.as_str())
            .collect::<Vec<_>>();
        let samples = program.sample_after_controls(root, inputs, &outputs, controls)?;
        Ok(applications
            .map(|a| (a, samples[&a.output_id].clone()))
            .collect())
    }

    pub fn sample_motion_calls(
        &self,
        motion: &str,
        seconds: f32,
    ) -> Result<Vec<(&Application, FunctionSample)>, Status> {
        if !self.content.function_wiring.roots.contains_key(motion) {
            return Ok(Vec::new());
        }
        let source = self
            .motion_source(motion)
            .ok_or_else(|| Status::error("MISSING_MOTION", motion))?;
        self.sample_calls(
            motion,
            &Arguments::from([(source.time.id.clone(), seconds.clamp(0., source.duration()))]),
        )
    }
}

impl DocumentState {
    pub fn check_physics_export(&self) -> Result<(), Status> {
        self.physics_export_conflicts()
            .next()
            .map_or(Ok(()), |(_, m)| {
                Err(Status::error("FUNCTION_EXPORT_UNSUPPORTED", m))
            })
    }

    fn physics_export_conflicts(&self) -> impl Iterator<Item = (String, String)> {
        self.physics_links().into_iter().map(|(id,owner)|{
            let message=format!("physics/{id} → rig/{owner}: physics3 expands shared configuration. Detach the call in a copy to export independently.");
            (id,message)
        })
    }

    /// Native archives preserve calls. Track-only exports must reject calls
    /// they cannot represent instead of silently dropping the nested tracks.
    pub fn check_flat_export(&self, motion: Option<&str>) -> Result<(), Status> {
        self.check_track_export(motion, false)
    }
    pub fn check_track_export(
        &self,
        motion: Option<&str>,
        bake_motion_scalars: bool,
    ) -> Result<(), Status> {
        let conflicts = self.track_export_conflicts(motion, bake_motion_scalars)?;
        if conflicts.is_empty() {
            Ok(())
        } else {
            Err(Status::error(
                "FUNCTION_EXPORT_UNSUPPORTED",
                conflicts
                    .into_iter()
                    .map(|(_, m)| m)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ))
        }
    }

    pub fn track_export_conflicts(
        &self,
        motion: Option<&str>,
        bake_motion_scalars: bool,
    ) -> Result<Vec<(String, String)>, Status> {
        let mut conflicts = Vec::new();
        if motion.is_none() {
            conflicts.extend(self.physics_export_conflicts());
            for id in self.expression_order() {
                conflicts.extend(
                    self.expression_export_conflicts(id)
                        .into_iter()
                        .map(|m| (id.clone(), m)),
                );
            }
        }
        if motion.is_none() || motion == Some(CHARACTER_INSTANCE) {
            for step in self.content.skeletal_constraints.ordered() {
                if matches!(step.kind, crate::skeleton::ConstraintKind::Function { .. }) {
                    conflicts.push((
                        step.id.clone(),
                        format!("{} → {} (ordered local rotation)", step.id, step.target),
                    ));
                }
            }
            for id in self.blend_binding_order() {
                if let Some(binding) = self
                    .blend_binding(id)
                    .filter(|b| b.constraint_mix == crate::BlendConstraintMix::Multiply)
                {
                    conflicts.push((
                        binding.target_id.clone(),
                        format!(
                            "delta/{id} → {} (multiply constraints {:?} would be lost)",
                            binding.target_id, binding.constraint_ids
                        ),
                    ));
                }
            }
        }
        for id in self.motion_order() {
            if motion.is_none_or(|m| m == id) {
                if let Some(mode @ (MixMode::Additive | MixMode::Multiply)) =
                    self.function_mix(PropertyHost::Motion(id))
                {
                    conflicts.push((
                        id.clone(),
                        format!(
                        "{id} (Function mix {mode:?} cannot be represented by flat motion tracks)"
                    ),
                    ));
                }
            }
        }
        let roots = &self.content.function_wiring.roots;
        let bound = motion.map_or(std::ops::Bound::Unbounded, std::ops::Bound::Included);
        for (id, w) in roots.range::<str, _>((bound, bound)) {
            let Some(program) = self.function_program() else {
                break;
            };
            let root = &program.instances()[id].function_id;
            for app in w.applications.values() {
                if id == CHARACTER_INSTANCE && self.is_ordinary_scene_application(app) {
                    continue;
                }
                if bake_motion_scalars
                    && self.motion(id).is_some()
                    && app.target.skeletal_channel().is_some()
                {
                    continue;
                }
                let (path, leaf, port) = program.output_source(root, &app.output_id)?;
                let source = match program.definition(leaf) {
                    Some(FunctionDef::Table(grid)) => grid.scalar(port).map_or_else(
                        || format!(" ({leaf}, {port})"),
                        |(unit, _)| format!(" ({leaf}, scalar grid {unit:?})"),
                    ),
                    Some(FunctionDef::ScalarOp(op)) => format!(" ({leaf}, {op:?})"),
                    _ => String::new(),
                };
                let blend = if app.target.control_id().is_some() {
                    format!(", blend {:?}", app.control_blend())
                } else {
                    String::new()
                };
                let weight = app
                    .weight()
                    .map_or_else(String::new, |w| format!(", weight {w:?}"));
                conflicts.push((target_id(&app.target).unwrap_or(id).to_owned(),format!(
                    "{id} / {}{source} → {:?} (application {}{blend}{weight}, sampled output would be lost)",
                    path.join(" / "),
                    app.target,
                    app.id
                )));
            }
        }
        Ok(conflicts)
    }
}

fn target_id(target: &Target) -> Option<&str> {
    use TimelineTarget as T;
    Some(match target {
        Target::Timeline { channel } => match channel {
            T::SourceDeform { attachment } => attachment,
            T::PhysicsReset { constraint } => constraint,
            _ => return None,
        },
        Target::Property { key, .. } => return key.object(),
        Target::MeshDomain { mesh_id } => mesh_id,
        Target::Part { part_id } => part_id,
        Target::Glue { glue_id } => glue_id,
        Target::ShapeDomain { target, .. } => target.as_str(),
        Target::Offscreen { offscreen_id, .. } => offscreen_id,
        Target::Delta { target_id, .. } => target_id,
        _ => return None,
    })
}

impl DocumentState {
    pub(in crate::state) fn same_character_outputs(&self, next: &Self) -> bool {
        let Some(root) = self.content.function_wiring.roots.get(CHARACTER_INSTANCE) else {
            return true;
        };
        let Some((a, b)) = self.function_program().zip(next.function_program()) else {
            return false;
        };
        let owner = &a.instances()[CHARACTER_INSTANCE].function_id;
        std::ptr::eq(a, b)
            || root
                .applications
                .values()
                .all(|app| a.same_output(b, owner, &app.output_id, app.weight()))
    }

    // Only for a validated single motion replacement. A solver retains its
    // entire program. Check all descendants, including unused ports, before
    // keeping that program. Sliders additionally depend on motion duration.
    pub(in crate::state) fn same_solver_definitions(&self, base: &Self) -> bool {
        let (Some(a), Some(b)) = (self.function_program(), base.function_program()) else {
            return false;
        };
        let mut pending = Vec::new();
        for c in self.content.skeletal_constraints.ordered() {
            match c.kind {
                crate::skeleton::ConstraintKind::Slider { .. } => return false,
                crate::skeleton::ConstraintKind::Function { .. } => pending.push(c.target.as_str()),
                _ => {}
            }
        }
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(def) = a.definition(id) else {
                return false;
            };
            if Some(def) != b.definition(id) {
                return false;
            }
            if let FunctionDef::Composite(body) = def {
                pending.extend(body.calls.iter().map(|call| call.function_id.as_str()));
            }
        }
        true
    }

    // A source edit can change the write without changing the sampled output.
    // Compare effective policies so making a default explicit stays a no-op.
    fn application_mix(&self, instance: &str, app: &Application) -> Option<MixMode> {
        let mode = if instance == CHARACTER_INSTANCE {
            self.function_program()?
                .character_mix(&app.output_id)
                .unwrap_or_else(|| app.control_blend().into())
        } else {
            self.function_mix_or_default(PropertyHost::Motion(instance))
        };
        if app.target.control_id().is_some() {
            return Some(mode);
        }
        let Target::Property { key, .. } = &app.target else {
            return None;
        };
        let kind = match key {
            PropertyKey::Bone { channel, .. } => Contribution::bone(*channel),
            PropertyKey::MeshAppearance { .. }
            | PropertyKey::MeshGeometry { .. }
            | PropertyKey::WarpPoints { .. }
                if instance != CHARACTER_INSTANCE =>
            {
                Contribution::Offset
            }
            _ => key.scene_scalar()?.contribution,
        };
        Some(mode.for_delta(kind))
    }

    pub(in crate::state) fn check_function_writes(&self, prior: &Self) -> Result<(), Status> {
        if !self.editor_state().objects.values().any(|f| f.locked) {
            return Ok(());
        }
        let model = self.content.model();
        for (a, b) in [(prior, self), (self, prior)] {
            let Some(program) = a.function_program() else {
                continue;
            };
            for step in a.content.skeletal_constraints.ordered() {
                let crate::skeleton::ConstraintKind::Function { outputs, .. } = &step.kind else {
                    continue;
                };
                for (out, bone) in outputs.iter().zip(&step.bones) {
                    if b.skeletal_constraint(&step.id) == Some(step)
                        && b.function_program().is_some_and(|other| {
                            program.same_output(other, &step.target, &out.port, None)
                        })
                    {
                        continue;
                    }
                    model.authoring_unlocked(&step.id)?;
                    model.authoring_unlocked(bone)?;
                }
            }
            for (id, root) in &a.content.function_wiring.roots {
                let owner = &program.instances()[id].function_id;
                for (&pos, app) in &root.applications {
                    if b.content
                        .function_wiring
                        .roots
                        .get(id)
                        .and_then(|w| w.applications.get(&pos))
                        == Some(app)
                        && a.application_mix(id, app) == b.application_mix(id, app)
                        && b.function_program().is_some_and(|other| {
                            program.same_output(other, owner, &app.output_id, app.weight())
                        })
                    {
                        continue;
                    }
                    model.authoring_unlocked(id)?;
                    if let Some(target) = target_id(&app.target) {
                        model.authoring_unlocked(target)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl DocumentBuilder {
    /// A duplicated motion keeps the same callees. Its local time controls
    /// are copied once per source so linked uses inside the copy stay linked.
    pub(in crate::state) fn duplicate_calls(
        &mut self,
        source: &str,
        copy: &str,
    ) -> Result<(), Status> {
        let mode = self.function_mix(PropertyHost::Motion(source));
        self.write_function_mix(PropertyHost::Motion(copy), mode);
        let Some(mut root) = self.content.function_wiring.roots.get(source).cloned() else {
            return Ok(());
        };
        let from = self
            .motion(source)
            .ok_or_else(|| Status::error("MISSING_MOTION", source))?;
        let to = self
            .motion(copy)
            .ok_or_else(|| Status::error("MISSING_MOTION", copy))?;
        let native: HashMap<String, String> = from
            .all_tracks()
            .zip(to.all_tracks())
            .map(|(a, b)| (a.id().to_owned(), b.id().to_owned()))
            .collect();
        let mut copies = HashMap::<String, String>::new();
        for call in root.calls.values_mut() {
            for arg in call.arguments.values_mut() {
                if let Argument::Output { call_id, .. } = arg {
                    if let Some(new) = native.get(call_id) {
                        *call_id = new.clone();
                    }
                }
            }
            if let Some(body) = self
                .content
                .function_library
                .get(&call.function_id)
                .cloned()
            {
                if matches!(
                    &*body,
                    FunctionDef::Curve(Curve {
                        signature: Some(_),
                        ..
                    })
                ) {
                    let new = copies
                        .entry(call.function_id.clone())
                        .or_insert_with(|| uuid::Uuid::new_v4().to_string());
                    Arc::make_mut(&mut self.content.function_library).insert(new.clone(), body);
                    call.function_id = new.clone();
                }
            }
        }
        for export in root.outputs.values_mut() {
            if let Some(new) = native.get(&export.call_id) {
                export.call_id = new.clone();
            }
        }
        Arc::make_mut(&mut self.content.function_wiring)
            .roots
            .insert(copy.into(), root);
        self.roots_touched.insert(RootDomain::Functions);
        Ok(())
    }
    pub(in crate::state) fn remove_caller(&mut self, instance: &str) {
        self.write_function_mix(PropertyHost::Motion(instance), None);
        if self.content.function_wiring.roots.contains_key(instance) {
            Arc::make_mut(&mut self.content.function_wiring)
                .roots
                .remove(instance);
            self.roots_touched.insert(RootDomain::Functions);
        }
    }
}
impl DocumentState {
    pub(in crate::state) fn check_deleted_callees(
        &self,
        prior: &Self,
        writes: &WriteSet,
    ) -> Result<(), Status> {
        for w in writes
            .records()
            .iter()
            .filter(|w| w.domain == RecordDomain::Motion && w.change == RecordChange::Deleted)
        {
            if let Some(c) = self
                .content
                .skeletal_constraints
                .shared_map()
                .values()
                .find(|c| {
                    matches!(c.kind, crate::skeleton::ConstraintKind::Slider { .. })
                        && c.target == w.id
                })
            {
                return Err(Status::error(
                    "SLIDER_MOTION_IN_USE",
                    format!("{} / {}", c.name, w.id),
                ));
            }
            let Some(source) = prior.motion_source(&w.id) else {
                continue;
            };
            let refers = |call: &Call| call.function_id == source.function_id;
            if self
                .content
                .function_wiring
                .roots
                .values()
                .any(|root| root.calls.values().any(refers))
                || self
                    .content
                    .function_library
                    .values()
                    .any(|d| matches!(&**d,FunctionDef::Composite(c) if c.calls.iter().any(refers)))
            {
                return Err(Status::error("FUNCTION_IN_USE", &w.id));
            }
        }
        Ok(())
    }
}
