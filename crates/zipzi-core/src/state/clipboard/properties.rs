//! Copy only the Character subgraph read by the pasted properties. Local
//! identifiers stay scoped to their copied definition. Root references and
//! published identities are renewed once for the entire selection.
use super::*;
use crate::function::{
    Argument, Call, Composite, FunctionDef, FunctionGraph, PropertyKey as K, StepTarget, Target,
    CHARACTER_INSTANCE,
};

fn object(key: &mut K) -> Option<&mut String> {
    Some(match key {
        K::MeshGeometry { mesh } | K::MeshAppearance { mesh, .. } | K::MeshOrder { mesh } => mesh,
        K::WarpAppearance { deformer, .. } | K::WarpPoints { deformer } => deformer,
        K::PartOrder { part } | K::PartOpacity { part } => part,
        K::Parameter { parameter } => parameter,
        K::Bone { bone, .. } => bone,
        K::SlotColor { slot, .. } => slot,
        K::Constraint { constraint, .. } => constraint,
        K::GlueIntensity { glue } => glue,
        K::Selection { member } => match member {
            StepTarget::Attachment { slot } | StepTarget::SlotOrder { slot } => slot,
            StepTarget::MeshOrder { mesh } | StepTarget::Sequence { mesh } => mesh,
        },
        K::ModelOpacity => return None,
    })
}

struct Copies<'a> {
    source: &'a FunctionGraph,
    objects: &'a BTreeMap<String, String>,
    definitions: HashMap<String, String>,
    calls: HashMap<String, String>,
    pending: Vec<String>,
    layout_ids: BTreeMap<String, String>,
    exports: HashMap<String, String>,
    body: Composite,
}

impl Copies<'_> {
    fn definition(&mut self, id: &str, to: &mut FunctionGraph) -> Result<String, Status> {
        if let Some(copy) = self.definitions.get(id) {
            return Ok(copy.clone());
        }
        let mut def = self.source.functions[id].clone();
        match &mut def {
            FunctionDef::Composite(body) => {
                for c in &mut body.calls {
                    self.callee(c, to)?;
                }
            }
            FunctionDef::Steps(track) => {
                for key in &mut track.keys {
                    key.id = new_id();
                    if let crate::function::StepValue::Attachment {
                        placeholder_id: Some(p),
                    } = &mut key.value
                    {
                        *p = mapped(self.objects, p);
                    }
                }
            }
            FunctionDef::Table(table) => {
                // An isolated column keeps its group's local IDs. Renew the
                // matching axes and samples together so a lossless rejoin
                // remains possible after copying the group.
                if table.sampling == crate::function::Sampling::Ordinary {
                    for axis in Arc::make_mut(&mut table.axes) {
                        axis.id = mapped(&self.layout_ids, &axis.id);
                        for sample in &mut axis.samples {
                            sample.id = mapped(&self.layout_ids, &sample.id);
                        }
                    }
                }
            }
            FunctionDef::Curve(_)
            | FunctionDef::Constant(_)
            | FunctionDef::ScalarOp(_)
            | FunctionDef::Mapping(_) => {}
            _ => return Err(Status::error("FUNCTION_SOURCE_REQUIRED", id)),
        }
        let copy = new_id();
        to.functions.insert(copy.clone(), def);
        self.definitions.insert(id.into(), copy.clone());
        Ok(copy)
    }

    fn callee(&mut self, call: &mut Call, to: &mut FunctionGraph) -> Result<(), Status> {
        if matches!(&self.source.functions[&call.function_id], FunctionDef::Table(t)
            if t.sampling == crate::function::Sampling::Ordinary)
        {
            call.arguments = std::mem::take(&mut call.arguments)
                .into_iter()
                .map(|(k, v)| (mapped(&self.layout_ids, &k), v))
                .collect();
        }
        call.function_id = self.definition(&call.function_id, to)?;
        Ok(())
    }

    fn argument(&mut self, arg: &mut Argument, to: &mut FunctionGraph) -> Result<(), Status> {
        match arg {
            Argument::Input(id) => {
                *id = mapped(self.objects, id);
                if !to.instances[CHARACTER_INSTANCE].drivers.contains_key(id) {
                    return Err(Status::error("MISSING_PARAMETER", id.as_str()));
                }
            }
            Argument::Output { call_id, .. } => *call_id = self.call(call_id),
            Argument::Constant { .. } => {}
        }
        Ok(())
    }

    fn call(&mut self, id: &str) -> String {
        self.calls
            .entry(id.to_owned())
            .or_insert_with(|| {
                self.pending.push(id.to_owned());
                new_id()
            })
            .clone()
    }

    // Argument chains can be much longer than the allowed composite depth.
    // Walk the dependency closure iteratively, once per root call.
    fn copy_calls(&mut self, root: &Composite, to: &mut FunctionGraph) -> Result<(), Status> {
        let by_id: HashMap<_, _> = root.calls.iter().map(|c| (c.id.as_str(), c)).collect();
        while let Some(id) = self.pending.pop() {
            let mut call = by_id[id.as_str()].clone();
            if call.weights.is_some() {
                return Err(Status::error("FUNCTION_SOURCE_REQUIRED", id));
            }
            call.id.clone_from(&self.calls[&id]);
            self.callee(&mut call, to)?;
            for arg in call.arguments.values_mut() {
                self.argument(arg, to)?;
            }
            self.body.calls.push(call);
        }
        Ok(())
    }
}

impl DocumentBuilder {
    pub(in crate::state) fn copy_property_calls(
        &mut self,
        source: &DocumentState,
        objects: &BTreeMap<String, String>,
    ) -> Result<(), Status> {
        for (from, to) in objects {
            if let Some(mode) = source.function_mix(PropertyHost::Parameter(from)) {
                self.write_function_mix(PropertyHost::Parameter(to), Some(mode));
            }
        }
        // The ordinary projection has already allocated new binding, axis
        // and sample IDs. Keep aliases and unused ports on that new layout.
        let mut definitions = HashMap::new();
        for id in source.binding_order() {
            let Some(dest) = objects.get(id) else {
                continue;
            };
            let old = source.mesh_shape(id).unwrap();
            self.publish_mesh_binding(dest)?;
            let Some(FunctionRecord::Published {
                source: shape,
                view,
            }) = self.content.bindings.get_mut(dest)
            else {
                return Err(Status::error("MISSING_BINDING", dest));
            };
            let next = Arc::make_mut(shape);
            next.call.function_id = definitions
                .entry(old.call.function_id.clone())
                .or_insert_with(|| next.call.function_id.clone())
                .clone();
            next.definition.outputs = old.definition.outputs.clone();
            next.ports = old.ports.clone();
            *view = Default::default();
            self.edited_mesh_sources.insert(dest.clone(), shape.clone());
        }
        for id in source.scene_binding_order() {
            let Some(dest) = objects.get(id) else {
                continue;
            };
            let Some(SceneFunction::Properties(old)) = source.scene_function(id) else {
                continue;
            };
            self.content.scene_bindings.publish(dest, None);
            let Some(FunctionRecord::Published {
                source: shape,
                view,
            }) = self.content.scene_bindings.get_mut(dest)
            else {
                return Err(Status::error("MISSING_BINDING", dest));
            };
            let SceneFunction::Properties(next) = Arc::make_mut(shape) else {
                return Err(Status::error("WRONG_BINDING_KIND", dest));
            };
            next.call.function_id = definitions
                .entry(old.call.function_id.clone())
                .or_insert_with(|| next.call.function_id.clone())
                .clone();
            *view = Default::default();
        }
        let Some(program) = source.function_program() else {
            return Ok(());
        };
        let mut apps = vec![];
        for original in source.function_applications(CHARACTER_INSTANCE) {
            let mut app = original.clone();
            let Target::Property { key, .. } = &mut app.target else {
                continue;
            };
            if let Some(group) = source.binding_for_property(key) {
                // Only skip connections supplied by the new domain. An
                // independent scalar call may also write the same channel.
                let domain = &program.instances()[CHARACTER_INSTANCE]
                    .applications
                    .iter()
                    .find(|a| a.id == group.id)
                    .ok_or_else(|| Status::error("MISSING_BINDING", &group.id))?
                    .output_id;
                if program
                    .shared_output_ports(CHARACTER_INSTANCE, domain, &original.output_id)?
                    .is_some()
                {
                    continue;
                }
            }
            let Some(id) = object(key) else { continue };
            let Some(dest) = objects.get(id) else {
                continue;
            };
            if original.target.mesh_absolute().is_some() {
                if let Some(group) = source.mesh_shape_for_target(id) {
                    let domain = program.instances()[CHARACTER_INSTANCE]
                        .applications
                        .iter()
                        .find(|a| a.id == group.application.id)
                        .unwrap();
                    if program
                        .shared_output_ports(
                            CHARACTER_INSTANCE,
                            &domain.output_id,
                            &original.output_id,
                        )?
                        .is_some()
                    {
                        continue;
                    }
                }
            }
            id.clone_from(dest);
            app.id = new_id();
            apps.push(app);
        }
        if apps.is_empty() {
            return Ok(());
        }
        let mut layout_ids = BTreeMap::new();
        for table in source
            .binding_order()
            .iter()
            .filter(|id| objects.contains_key(*id))
            .map(|id| source.mesh_shape(id).unwrap())
            .chain(
                source
                    .scene_binding_order()
                    .iter()
                    .filter(|id| objects.contains_key(*id))
                    .filter_map(|id| match source.scene_function(id)? {
                        SceneFunction::Properties(f) => Some(f),
                        _ => None,
                    }),
            )
        {
            for axis in table.definition.axes.iter() {
                for key in std::iter::once(&axis.id).chain(axis.samples.iter().map(|s| &s.id)) {
                    if let Some(dest) = objects.get(key) {
                        layout_ids.insert(key.clone(), dest.clone());
                    }
                }
            }
        }
        let graph = program.graph();
        let FunctionDef::Composite(root) = &graph.functions[CHARACTER_INSTANCE] else {
            unreachable!()
        };
        let mut copies = Copies {
            source: graph,
            objects,
            layout_ids,
            pending: Vec::new(),
            definitions,
            calls: Default::default(),
            exports: Default::default(),
            body: Default::default(),
        };
        self.edit_functions(|to, _| {
            for app in &mut apps {
                if let Some(weight) = &mut app.weight {
                    copies.argument(weight, to)?;
                }
                if let Some(id) = copies.exports.get(&app.output_id) {
                    app.output_id = id.clone();
                    continue;
                }
                let mut e = root
                    .outputs
                    .iter()
                    .find(|e| e.id == app.output_id)
                    .unwrap()
                    .clone();
                e.call_id = copies.call(&e.call_id);
                e.id = new_id();
                copies.exports.insert(app.output_id.clone(), e.id.clone());
                app.output_id = e.id.clone();
                copies.body.outputs.push(e);
            }
            copies.copy_calls(root, to)?;
            let Some(FunctionDef::Composite(root)) = to.functions.get_mut(CHARACTER_INSTANCE)
            else {
                return Err(Status::error("MISSING_COMPOSITE", CHARACTER_INSTANCE));
            };
            root.calls.extend(copies.body.calls);
            root.outputs.extend(copies.body.outputs);
            to.instances
                .get_mut(CHARACTER_INSTANCE)
                .unwrap()
                .applications
                .extend(apps);
            Ok(())
        })
    }
}
