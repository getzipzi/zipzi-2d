//! Stage registrations retain only host metadata and ordered stage references.
//! The reader consumes each root once. Rebuilding and comparing the full typed
//! graph before publication also checks ports, arguments, exports and order.
use super::*;
use zipzi_core::{
    document::{
        CursorPreviewBinding, ExpressionEntry, PhysicsDefinition, PhysicsInput, PhysicsSetting,
        PoseEntry, PoseGroup, PoseLink, ReferenceEntry,
    },
    function::{
        Argument, Composite, Driver, FunctionDef, Instance, ScalarMapping, Stage, StageBinding,
        Target, Unit,
    },
    skeleton::{BoneRecord, ConstraintKind, RigConstraint, SkinRecord, SkinSettings},
};
type Extra = BTreeMap<String, serde_json::Value>;
type Origins = Option<BTreeMap<String, String>>;
type Result<T> = std::result::Result<T, Status>;

pub(super) type Staged<
    G = FunctionGraph,
    C = zipzi_core::state::function_data::FunctionCatalog,
    B = BoneRecord,
> = Document<ExpressionUse, PoseUse, PhysicsUse, Rig<B>, Model, Preview, G, C>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExpressionUse {
    binding: StageBinding,
    name: String,
    file_type: Option<String>,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    source_instance: Option<String>,
    entry_extensions: BTreeMap<String, Extra>,
    extensions: Extra,
    opaque_source_ids: Origins,
    opaque_source_content_hash: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PoseUse {
    binding: StageBinding,
    file_type: Option<String>,
    fade_in: Option<f32>,
    names: BTreeMap<String, String>,
    extensions: Extra,
    opaque_source_ids: Origins,
    opaque_source_content_hash: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PhysicsUse {
    binding: StageBinding,
    version: u32,
    meta: zipzi_core::physics::PhysicsMeta,
    registrations: BTreeMap<String, RigUse>,
    extensions: Extra,
    opaque_source_ids: Origins,
    opaque_source_content_hash: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RigUse {
    external_id: String,
    enabled: bool,
    extensions: Extra,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    node_ids: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rig<B = BoneRecord> {
    bones: Vec<B>,
    slots: Vec<super::super::sequence::NativeSlot>,
    skins: Vec<SkinRecord>,
    skin_settings: Option<SkinSettings>,
    skeletal_constraints: Vec<Constraint>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
enum Constraint {
    Slider(RigConstraint),
    Function {
        binding: StageBinding,
        name: String,
        skin_required: bool,
        after: Option<String>,
    },
    Solver {
        binding: StageBinding,
        name: String,
        skin_required: bool,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Model {
    registration: Model3Settings,
    effects: BTreeMap<String, StageBinding>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preview {
    preferences: EditorState,
    cursor: Option<Vec<StageBinding>>,
    breath: Option<Vec<StageBinding>>,
}

fn invalid(id: &str) -> Status {
    Status::error("INVALID_FUNCTION_LAYOUT", id)
}
fn require(test: bool, id: &str) -> Result<()> {
    if test {
        Ok(())
    } else {
        Err(invalid(id))
    }
}

// Move the untouched scene and catalog directly. Avoid a second DOM or a
// serialized copy of the large mesh, curve and resource arrays.
macro_rules! assemble {
    ($doc:ident,$expressions:expr,$pose:expr,$physics:expr,$rig:expr,$model:expr,$editor:expr, $graph:expr, $catalog:expr) => {
        Document {
            extra: $doc.extra,
            id: $doc.id,
            setup: $doc.setup,
            assets: $doc.assets,
            scene: Scene {
                parts: $doc.scene.parts,
                transforms: $doc.scene.transforms,
                meshes: $doc.scene.meshes,
                draw_order_groups: $doc.scene.draw_order_groups,
                glues: $doc.scene.glues,
                offscreens: $doc.scene.offscreens,
                skeletal: $rig,
            },
            function_graph: $graph,
            function_catalog: $catalog,
            character_instance: $doc.character_instance,
            motion_instances: $doc.motion_instances,
            motion_properties: $doc.motion_properties,
            motion_groups: $doc.motion_groups,
            motion_roots: $doc.motion_roots,
            display_info: $doc.display_info,
            hierarchy_order: $doc.hierarchy_order,
            missing_attachments: $doc.missing_attachments,
            package_attachments: $doc.package_attachments,
            expressions: $expressions,
            pose: $pose,
            physics: $physics,
            model3_settings: $model,
            editor_state: $editor,
        }
    };
}

pub(super) fn decode_switches(
    mut d: Staged<
        &serde_json::value::RawValue,
        &serde_json::value::RawValue,
        &serde_json::value::RawValue,
    >,
) -> Result<Staged> {
    let s = d.scene.skeletal;
    let rig = Rig {
        bones: s
            .bones
            .into_iter()
            .map(reflection::bone)
            .collect::<Result<_>>()?,
        slots: s.slots,
        skins: s.skins,
        skin_settings: s.skin_settings,
        skeletal_constraints: s.skeletal_constraints,
    };
    let (graph, catalog) = reflection::graph(
        d.function_graph,
        d.function_catalog,
        &mut d.motion_properties,
    )?;
    Ok(assemble!(
        d,
        d.expressions,
        d.pose,
        d.physics,
        rig,
        d.model3_settings,
        d.editor_state,
        graph,
        catalog
    ))
}

const STAGE_LIMIT: usize = 1_000_000;

// Count every use of shared configuration before expanding domain views.
// Apply the same limit when saving so a writer cannot emit an unreadable file.
fn charge(remaining: &mut usize, leaf: &str, def: &FunctionDef) -> Result<()> {
    let size = match def {
        FunctionDef::PhysicsRig(r) => r.inputs.len() + r.nodes.len(),
        FunctionDef::Curve(c) => c.segments.len() + 1,
        FunctionDef::PoseGroup(g) => g.entries.len(),
        FunctionDef::RigSolver(_)
        | FunctionDef::Mapping(_)
        | FunctionDef::Constant(_)
        | FunctionDef::Composite(_) => 1,
        _ => return Err(invalid(leaf)),
    };
    *remaining = remaining
        .checked_sub(size + 1)
        .ok_or_else(|| Status::error("RESOURCE_LIMIT", "Stage expansion limit exceeded"))?;
    Ok(())
}

pub(super) fn encode(mut d: Document, state: &DocumentState) -> Result<Staged> {
    let graph = state.native_stage_graph()?;
    let mut remaining = STAGE_LIMIT;
    for def in graph.functions.values() {
        if let FunctionDef::Composite(c) = def {
            for call in &c.calls {
                let key = &call.function_id;
                charge(
                    &mut remaining,
                    key,
                    graph
                        .functions
                        .get(key)
                        .or_else(|| {
                            d.function_graph
                                .functions
                                .get(key)
                                .filter(|d| matches!(d, FunctionDef::Composite(_)))
                        })
                        .ok_or_else(|| invalid(key))?,
                )?;
            }
        }
    }
    for (key, value) in graph.functions {
        if d.function_graph
            .functions
            .insert(key.clone(), value)
            .is_some()
        {
            return Err(invalid(&key));
        }
    }
    for (key, value) in graph.instances {
        if d.function_graph
            .instances
            .insert(key.clone(), value)
            .is_some()
        {
            return Err(invalid(&key));
        }
    }
    let expressions = d
        .expressions
        .into_iter()
        .map(|asset| {
            let e = asset.fields;
            let binding = state
                .expression_binding(&e.id)
                .ok_or_else(|| invalid(&e.id))?
                .clone();
            Ok(ExpressionUse {
                binding,
                name: e.name,
                file_type: e.file_type,
                fade_in: e.fade_in,
                fade_out: e.fade_out,
                entry_extensions: e
                    .entries
                    .into_iter()
                    .filter(|v| !v.extensions.is_empty())
                    .map(|v| (v.id, v.extensions))
                    .collect(),
                extensions: e.extensions,
                opaque_source_ids: e.opaque_source_ids,
                opaque_source_content_hash: e.opaque_source_content_hash,
                source_instance: asset.source_instance,
            })
        })
        .collect::<Result<_>>()?;
    let pose = d.pose.map(|asset| {
        let a = Arc::unwrap_or_clone(asset);
        PoseUse {
            binding: state.pose_binding().unwrap().clone(),
            file_type: a.file_type,
            fade_in: a.fade_in,
            names: a
                .groups
                .iter()
                .map(|g| (g.id.clone(), g.name.clone()))
                .collect(),
            extensions: a.extensions,
            opaque_source_ids: a.opaque_source_ids,
            opaque_source_content_hash: a.opaque_source_content_hash,
        }
    });
    let links = state.physics_links();
    let physics = d.physics.map(|asset| {
        let a = Arc::unwrap_or_clone(asset);
        let registrations = a
            .data
            .settings
            .iter()
            .map(|g| {
                (
                    g.id.clone(),
                    RigUse {
                        enabled: g.enabled,
                        external_id: g.external_id.clone(),
                        extensions: g.extensions.clone(),
                        node_ids: if links.contains_key(&g.id) {
                            g.vertices.iter().map(|n| n.id.clone()).collect()
                        } else {
                            vec![]
                        },
                    },
                )
            })
            .collect();
        PhysicsUse {
            binding: state.physics_binding().unwrap().clone(),
            version: a.data.version,
            meta: a.data.meta,
            registrations,
            extensions: a.data.extensions,
            opaque_source_ids: a.opaque_source_ids,
            opaque_source_content_hash: a.opaque_source_content_hash,
        }
    });
    let s = d.scene.skeletal;
    let skeletal_constraints = s
        .skeletal_constraints
        .into_iter()
        .map(|c| {
            if matches!(c.kind, ConstraintKind::Slider { .. }) {
                return Ok(Constraint::Slider(c));
            }
            let binding = state
                .constraint_binding(&c.id)
                .ok_or_else(|| invalid(&c.id))?;
            if let ConstraintKind::Function { after, .. } = c.kind {
                return Ok(Constraint::Function {
                    binding,
                    name: c.name,
                    skin_required: c.skin_required,
                    after,
                });
            }
            Ok(Constraint::Solver {
                binding,
                name: c.name,
                skin_required: c.skin_required,
            })
        })
        .collect::<Result<_>>()?;
    let rig = Rig {
        bones: s.bones,
        slots: super::super::sequence::encode(s.slots, &mut d.scene.meshes),
        skins: s.skins,
        skin_settings: s.skin_settings,
        skeletal_constraints,
    };
    let mut registration = d.model3_settings;
    let effects: BTreeMap<_, _> = state
        .effects()
        .map(|e| (e.binding.owner.clone(), e.binding.clone()))
        .collect();
    for group in registration.groups.iter_mut().flatten() {
        if effects.contains_key(&group.id) {
            group.parameters.clear();
        }
    }
    let model = Model {
        registration,
        effects,
    };
    let mut preferences = d.editor_state;
    let cursor = preferences.cursor_preview_bindings.take().map(|rows| {
        rows.into_keys()
            .map(|owner| StageBinding {
                instance_id: format!("interactive/cursor/{owner}"),
                phase: Stage::Cursor,
                owner,
            })
            .collect()
    });
    let breath = preferences
        .breath_preview_parameters
        .take()
        .map(|_| state.breath_binding().into_iter().collect());
    // A registered breath call owns its preset. Without explicit targets,
    // retain the preference so re-enabling the effect restores its settings.
    if preferences.breath_preset.is_some()
        && state
            .editor_state()
            .breath_preview_parameters
            .as_ref()
            .is_some_and(|ids| !ids.is_empty())
    {
        preferences.breath_preset = None;
    }
    let editor = Preview {
        preferences,
        cursor,
        breath,
    };
    Ok(assemble!(
        d,
        expressions,
        pose,
        physics,
        rig,
        model,
        editor,
        d.function_graph,
        d.function_catalog
    ))
}

struct Reader<'a> {
    graph: &'a mut FunctionGraph,
    stages: FunctionGraph,
    remaining: usize,
}

impl Reader<'_> {
    fn take(
        &mut self,
        b: &StageBinding,
        phase: Stage,
    ) -> Result<(&Composite, &Instance, &FunctionGraph)> {
        let id = &b.instance_id;
        require(b.phase == phase, id)?;
        let use_site = self.graph.instances.remove(id).ok_or_else(|| invalid(id))?;
        require(use_site.function_id == *id, id)?;
        let Some(FunctionDef::Composite(c)) = self.graph.functions.remove(id) else {
            return Err(invalid(id));
        };
        for call in &c.calls {
            let leaf = &call.function_id;
            // Shared library composites remain owned by the document.
            if matches!(b.phase, Stage::Expression | Stage::Skeletal)
                && matches!(
                    self.graph.functions.get(leaf),
                    Some(FunctionDef::Composite(_))
                )
            {
                charge(&mut self.remaining, leaf, &self.graph.functions[leaf])?;
                continue;
            }
            if let Some(def) = self.graph.functions.remove(leaf) {
                require(!matches!(def, FunctionDef::Composite(_)), leaf)?;
                self.stages.functions.insert(leaf.clone(), def);
            }
            let def = self
                .stages
                .functions
                .get(leaf)
                .ok_or_else(|| invalid(leaf))?;
            charge(&mut self.remaining, leaf, def)?;
        }
        self.stages.instances.insert(id.clone(), use_site);
        self.stages
            .functions
            .insert(id.clone(), FunctionDef::Composite(c));
        let FunctionDef::Composite(c) = &self.stages.functions[id] else {
            unreachable!()
        };
        Ok((c, &self.stages.instances[id], &self.stages))
    }

    fn expression(&mut self, mut r: ExpressionUse) -> Result<Expression> {
        let (root, inst, stages) = self.take(&r.binding, Stage::Expression)?;
        let mut entries = Vec::new();
        let calls: std::collections::HashMap<_, _> =
            root.calls.iter().map(|c| (&c.id, c)).collect();
        for app in &inst.applications {
            // Every entry still owns the value to restore on disconnect.
            let call = calls.get(&app.id).ok_or_else(|| invalid(&app.id))?;
            let Target::Expression { parameter, blend } = &app.target else {
                return Err(invalid(&app.id));
            };
            let value = match stages
                .functions
                .get(&call.function_id)
                .ok_or_else(|| invalid(&call.function_id))?
            {
                FunctionDef::Constant(c) => c.value,
                FunctionDef::Curve(c) => c.initial.value,
                _ => return Err(invalid(&call.id)),
            };
            entries.push(ExpressionEntry {
                id: app.id.clone(),
                value,
                blend: *blend,
                target: parameter.clone(),
                extensions: r.entry_extensions.remove(&app.id).unwrap_or_default(),
            });
        }
        require(r.entry_extensions.is_empty(), &r.binding.owner)?;
        Ok(Expression {
            fields: zipzi_contract::document::ExpressionAsset {
                id: r.binding.owner,
                name: r.name,
                file_type: r.file_type,
                fade_in: r.fade_in,
                fade_out: r.fade_out,
                entries,
                extensions: r.extensions,
                opaque_source_ids: r.opaque_source_ids,
                opaque_source_content_hash: r.opaque_source_content_hash,
            },
            source_instance: r.source_instance,
        })
    }
    fn pose(&mut self, mut r: PoseUse) -> Result<Arc<PoseAsset>> {
        let (root, inst, stages) = self.take(&r.binding, Stage::Pose)?;
        let mut groups = Vec::new();
        // The pose stage publishes every group's opacity before copying any
        // links. Reattach the trailing links to their owning entry by port.
        let mut apps = inst
            .applications
            .iter()
            .filter(|a| matches!(a.target, Target::Pose { .. }));
        let mut trailing = inst
            .applications
            .iter()
            .filter(|a| matches!(a.target, Target::PoseLink { .. }))
            .peekable();
        for call in &root.calls {
            let FunctionDef::PoseGroup(group) = &stages.functions[&call.function_id] else {
                return Err(invalid(&call.id));
            };
            let mut entries = vec![];
            for port in &group.entries {
                let Some(Target::Pose { part }) = apps.next().map(|a| &a.target) else {
                    return Err(invalid(&port.id));
                };
                let mut links = vec![];
                while let Some(a) = trailing.next_if(|a| a.output_id == port.id) {
                    let Target::PoseLink { part } = &a.target else {
                        return Err(invalid(&a.id));
                    };
                    links.push(PoseLink {
                        id: a.id.clone(),
                        target: part.clone(),
                    });
                }
                entries.push(PoseEntry {
                    id: port.id.clone(),
                    part: part.clone(),
                    links: port.has_links.then(|| links.into()),
                    extensions: port.extensions.clone(),
                });
            }
            let name = r.names.remove(&call.id).ok_or_else(|| invalid(&call.id))?;
            groups.push(PoseGroup {
                id: call.id.clone(),
                name,
                entries: entries.into(),
            });
        }
        require(
            r.names.is_empty() && apps.next().is_none() && trailing.next().is_none(),
            &r.binding.owner,
        )?;
        Ok(Arc::new(PoseAsset {
            id: r.binding.owner,
            file_type: r.file_type,
            fade_in: r.fade_in,
            groups: groups.into(),
            extensions: r.extensions,
            opaque_source_ids: r.opaque_source_ids,
            opaque_source_content_hash: r.opaque_source_content_hash,
        }))
    }
    fn physics(&mut self, mut r: PhysicsUse) -> Result<Arc<PhysicsAsset>> {
        let (root, inst, stages) = self.take(&r.binding, Stage::Physics)?;
        let mut apps = inst.applications.iter().zip(&root.outputs).peekable();
        let mut settings = vec![];
        for call in &root.calls {
            let FunctionDef::PhysicsRig(rig) = &stages.functions[&call.function_id] else {
                return Err(invalid(&call.id));
            };
            let meta = r
                .registrations
                .remove(&call.id)
                .ok_or_else(|| invalid(&call.id))?;
            let mut vertices = rig.nodes.clone();
            require(
                if call.function_id == format!("{}/rig/{}", r.binding.instance_id, call.id) {
                    meta.node_ids.is_empty()
                } else {
                    meta.node_ids.len() == vertices.len()
                },
                &call.id,
            )?;
            for (v, id) in vertices.iter_mut().zip(meta.node_ids) {
                v.id = id;
            }
            let mut inputs = vec![];
            for port in &rig.inputs {
                let row = call
                    .arguments
                    .get(&port.id)
                    .and_then(|a| a.input())
                    .ok_or_else(|| invalid(&port.id))?;
                let Some(Driver::PhysicsInput {
                    source,
                    reference_extensions,
                }) = inst.drivers.get(row)
                else {
                    return Err(invalid(row));
                };
                inputs.push(PhysicsInput {
                    id: row.into(),
                    source: source.clone(),
                    reference_extensions: reference_extensions.clone(),
                    weight: port.weight,
                    kind: port.axis,
                    reflect: port.reflect,
                    extensions: port.extensions.clone(),
                });
            }
            let mut outputs = vec![];
            while let Some((app, _)) = apps.next_if(|(_, export)| export.call_id == call.id) {
                let Target::Physics { mapping } = &app.target else {
                    return Err(invalid(&app.id));
                };
                outputs.push(mapping.clone());
            }
            settings.push(Arc::new(PhysicsSetting {
                id: call.id.clone(),
                external_id: meta.external_id,
                enabled: meta.enabled,
                inputs,
                outputs,
                normalization: rig.normalization.clone(),
                vertices,
                extensions: meta.extensions,
            }));
        }
        require(r.registrations.is_empty(), &r.binding.owner)?;
        Ok(Arc::new(PhysicsAsset {
            id: r.binding.owner,
            data: PhysicsDefinition {
                version: r.version,
                meta: r.meta,
                settings,
                extensions: r.extensions,
            },
            opaque_source_ids: r.opaque_source_ids,
            opaque_source_content_hash: r.opaque_source_content_hash,
        }))
    }

    fn constraint(&mut self, c: Constraint) -> Result<RigConstraint> {
        match c {
            Constraint::Slider(c) if matches!(c.kind, ConstraintKind::Slider { .. }) => Ok(c),
            Constraint::Slider(c) => Err(invalid(&c.id)),
            Constraint::Function {
                binding,
                name,
                skin_required,
                after,
            } => {
                use zipzi_core::skeleton::{RotationOutput, SolverSource};
                let (root, inst, _) = self.take(&binding, Stage::Skeletal)?;
                let [call] = root.calls.as_slice() else {
                    return Err(invalid(&binding.owner));
                };
                let mut inputs = BTreeMap::new();
                for (port, arg) in &call.arguments {
                    let source = match arg {
                        Argument::Constant { unit, value } => SolverSource::Constant {
                            unit: *unit,
                            value: *value,
                        },
                        Argument::Input(p) => match inst.drivers.get(p) {
                            Some(Driver::LocalRotation { bone }) => {
                                SolverSource::LocalRotation { bone: bone.clone() }
                            }
                            Some(Driver::SolverParameter { parameter }) => {
                                SolverSource::Parameter {
                                    parameter: parameter.clone(),
                                }
                            }
                            _ => return Err(invalid(port)),
                        },
                        _ => return Err(invalid(port)),
                    };
                    inputs.insert(port.clone(), source);
                }
                let mut outputs = vec![];
                let mut bones = vec![];
                let ports: BTreeMap<_, _> =
                    root.outputs.iter().map(|e| (&e.id, &e.output_id)).collect();
                for app in &inst.applications {
                    let Some(Argument::Constant {
                        unit: Unit::Weight,
                        value,
                    }) = app.weight
                    else {
                        return Err(invalid(&app.id));
                    };
                    let port = ports.get(&app.output_id).ok_or_else(|| invalid(&app.id))?;
                    bones.push(app.rotation_bone().ok_or_else(|| invalid(&app.id))?.into());
                    outputs.push(RotationOutput {
                        port: port.to_string(),
                        weight: value,
                    });
                }
                Ok(RigConstraint {
                    id: binding.owner,
                    name,
                    skin_required,
                    target: call.function_id.clone(),
                    kind: ConstraintKind::Function {
                        inputs,
                        outputs,
                        after,
                    },
                    bones,
                    setup: Default::default(),
                    globals: vec![],
                    legacy_spine_42: false,
                })
            }
            Constraint::Solver {
                binding,
                name,
                skin_required,
            } => {
                let (root, inst, stages) = self.take(&binding, Stage::Skeletal)?;
                let ([call], [app]) = (&root.calls[..], &inst.applications[..]) else {
                    return Err(invalid(&binding.owner));
                };
                let Some(FunctionDef::RigSolver(config)) = stages.functions.get(&call.function_id)
                else {
                    return Err(invalid(&call.id));
                };
                let Target::Rig { binding: use_site } = &app.target else {
                    return Err(invalid(&app.id));
                };
                require(
                    !matches!(
                        config.solver,
                        ConstraintKind::Slider { .. } | ConstraintKind::Function { .. }
                    ),
                    &binding.owner,
                )?;
                Ok(RigConstraint {
                    id: binding.owner,
                    name,
                    skin_required,
                    kind: config.solver.clone(),
                    legacy_spine_42: config.legacy_spine_42,
                    target: use_site.target.clone(),
                    bones: use_site.bones.clone(),
                    setup: use_site.setup.clone(),
                    globals: use_site.globals.clone(),
                })
            }
        }
    }

    fn model(&mut self, mut m: Model) -> Result<Model3Settings> {
        for group in m.registration.groups.iter_mut().flatten() {
            if let Some(b) = m.effects.remove(&group.id) {
                require(
                    group.parameters.is_empty() && b.owner == group.id,
                    &group.id,
                )?;
                let (_, inst, _) = self.take(&b, Stage::MotionEffect)?;
                for a in &inst.applications {
                    let Target::EffectMember { member } = &a.target else {
                        return Err(invalid(&a.id));
                    };
                    group.parameters.push(ReferenceEntry {
                        id: a.id.clone(),
                        target: member.clone(),
                    });
                }
            }
        }
        require(m.effects.is_empty(), "model3_settings")?;
        Ok(m.registration)
    }

    fn editor(&mut self, e: Preview) -> Result<EditorState> {
        let mut p = e.preferences;
        require(
            p.cursor_preview_bindings.is_none() && p.breath_preview_parameters.is_none(),
            "editor_state",
        )?;
        if let Some(rows) = e.cursor {
            let mut bindings = BTreeMap::new();
            for b in rows {
                let (root, inst, stages) = self.take(&b, Stage::Cursor)?;
                let [call] = &root.calls[..] else {
                    return Err(invalid(&b.owner));
                };
                let FunctionDef::Mapping(ScalarMapping::Cursor {
                    influence_percent,
                    reversed,
                    ..
                }) = &stages.functions[&call.function_id]
                else {
                    return Err(invalid(&call.id));
                };
                let Some(Driver::Cursor { axis }) = inst.drivers.get("axis") else {
                    return Err(invalid(&call.id));
                };
                require(
                    bindings
                        .insert(
                            b.owner,
                            CursorPreviewBinding {
                                axis: *axis,
                                influence_percent: *influence_percent,
                                reversed: *reversed,
                            },
                        )
                        .is_none(),
                    &b.instance_id,
                )?;
            }
            p.cursor_preview_bindings = Some(bindings);
        }
        if let Some(rows) = e.breath {
            require(rows.len() <= 1, "breath")?;
            let mut ids = vec![];
            for b in rows {
                let (body, inst, stages) = self.take(&b, Stage::Breath)?;
                require(p.breath_preset.is_none(), "duplicate breath preset")?;
                let [call] = body.calls.as_slice() else {
                    return Err(invalid(&b.owner));
                };
                match &stages.functions[&call.function_id] {
                    FunctionDef::Mapping(ScalarMapping::Breath) => {}
                    FunctionDef::Mapping(ScalarMapping::Periodic { preset }) => {
                        p.breath_preset = Some(*preset)
                    }
                    _ => return Err(invalid(&b.owner)),
                }
                for app in &inst.applications {
                    let Target::Breath { parameter } = &app.target else {
                        return Err(invalid(&app.id));
                    };
                    ids.push(parameter.clone());
                }
            }
            p.breath_preview_parameters = Some(ids);
        }
        Ok(p)
    }
}

pub(super) fn decode(mut d: Staged) -> Result<(Document, FunctionGraph)> {
    let mut reader = Reader {
        graph: &mut d.function_graph,
        stages: Default::default(),
        remaining: STAGE_LIMIT,
    };
    let expressions = d
        .expressions
        .into_iter()
        .map(|e| reader.expression(e))
        .collect::<Result<_>>()?;
    let pose = d.pose.map(|p| reader.pose(p)).transpose()?;
    let physics = d.physics.map(|p| reader.physics(p)).transpose()?;
    let s = d.scene.skeletal;
    let skeletal_constraints = s
        .skeletal_constraints
        .into_iter()
        .map(|c| reader.constraint(c))
        .collect::<Result<_>>()?;
    let rig = SkeletalRecords {
        bones: s.bones,
        slots: super::super::sequence::decode(s.slots, &mut d.scene.meshes)?,
        skins: s.skins,
        skin_settings: s.skin_settings,
        skeletal_constraints,
    };
    let model = reader.model(d.model3_settings)?;
    if let Some(b) = d.editor_state.breath.iter().flatten().next() {
        require(b.owner == d.id, "breath")?;
    }
    let editor = reader.editor(d.editor_state)?;
    let stages = reader.stages;
    Ok((
        assemble!(
            d,
            expressions,
            pose,
            physics,
            rig,
            model,
            editor,
            d.function_graph,
            d.function_catalog
        ),
        stages,
    ))
}

#[test]
fn expansion_counts_each_call_before_materializing_views() {
    let def = FunctionDef::Constant(zipzi_core::function::Constant {
        unit: zipzi_core::function::Unit::Control,
        value: 0.,
    });
    let mut budget = 2;
    charge(&mut budget, "shared", &def).unwrap();
    assert_eq!(
        charge(&mut budget, "shared", &def).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
}
