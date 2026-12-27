use super::*;

/// Build one composite in execution order. Stored function IDs decide sharing,
/// never equality of the numerical payload.
struct Root<'a> {
    graph: &'a mut FunctionGraph,
    definition: Composite,
    instance: Instance,
}

impl<'a> Root<'a> {
    fn new(graph: &'a mut FunctionGraph, function_id: &str) -> Self {
        Self {
            graph,
            definition: Composite::default(),
            instance: Instance {
                mix_modes: Default::default(),
                function_id: function_id.into(),
                drivers: BTreeMap::new(),
                applications: Vec::new(),
            },
        }
    }

    fn input(&mut self, input: &Input, driver: &Driver) {
        self.definition.inputs.push(input.clone());
        self.instance
            .drivers
            .insert(input.id.clone(), driver.clone());
    }

    fn call(&mut self, call: &Call, body: FunctionDef) -> Result<(), Status> {
        use std::collections::btree_map::Entry;
        match self.graph.functions.entry(call.function_id.clone()) {
            Entry::Occupied(entry) if entry.get() != &body => {
                return Err(Status::error("CONFLICTING_FUNCTION", entry.key()))
            }
            Entry::Occupied(_) => {}
            Entry::Vacant(entry) => {
                entry.insert(body);
            }
        }
        self.definition.calls.push(call.clone());
        Ok(())
    }

    fn output(
        &mut self,
        call: &Call,
        body: FunctionDef,
        export: Export,
        application: &Application,
    ) -> Result<(), Status> {
        self.call(call, body)?;
        self.definition.outputs.push(export);
        self.instance.applications.push(application.clone());
        Ok(())
    }

    fn events(&mut self, source: &MotionSource) -> Result<(), Status> {
        if let Some(usage) = &source.event_stream {
            self.output(
                &usage.call,
                (*usage.definition).clone(),
                usage.export(),
                &usage.application,
            )?;
        }
        Ok(())
    }

    fn finish(self, id: &str) -> Result<(), Status> {
        if self
            .graph
            .functions
            .insert(
                self.instance.function_id.clone(),
                FunctionDef::Composite(self.definition),
            )
            .is_some()
            || self
                .graph
                .instances
                .insert(id.into(), self.instance)
                .is_some()
        {
            return Err(Status::error("DUPLICATE_ID", id));
        }
        Ok(())
    }
}

/// Validation models and ordinary clips only need this motion's timeline leaves.
pub(crate) fn slider_program(
    clip: &MotionClipView,
    rig: &crate::skeleton::Skeleton,
    projection: bool,
) -> Result<Arc<FunctionProgram>, Status> {
    let source = MotionSource::from_clip(clip.clone(), None, None);
    let mut graph = FunctionGraph::default();
    let mut root = Root::new(&mut graph, &source.function_id);
    root.input(&source.time, &source.driver);
    for usage in source.tracks.iter() {
        // Controls are never consumed by a slider. A projection cannot
        // distinguish a control-only clip from one with nested bone tracks.
        // The complete program still rejects control-only targets.
        if projection && usage.application.target.control_id().is_some() {
            continue;
        }
        root.output(
            &usage.call,
            (*usage.definition).clone(),
            usage.export(),
            &usage.application,
        )?;
    }
    root.events(&source)?;
    root.finish(&source.id)?;
    crate::function::bind_slider_calls(
        &mut graph,
        rig.constraints.iter().filter(|c| c.target == clip.id),
    )?;
    let ranges = source
        .meta_extensions
        .source_key_range()
        .map(|r| (source.function_id.as_str(), r))
        .into_iter()
        .collect();
    FunctionProgram::compile_with_ranges(Arc::new(graph), &ranges, None).map(Arc::new)
}

impl FunctionData {
    fn add_motion(&mut self, source: &MotionSource) -> Result<(), Status> {
        let mut root = Root::new(&mut self.function_graph, &source.function_id);
        root.input(&source.time, &source.driver);
        let mut track_properties = BTreeMap::new();
        for usage in source.tracks.iter() {
            root.output(
                &usage.call,
                (*usage.definition).clone(),
                usage.export(),
                &usage.application,
            )?;
            track_properties.insert(
                usage.application.id.clone(),
                TrackProperties {
                    key_aliases: usage.key_aliases.clone(),
                    fade_in: usage.fade_in,
                    fade_out: usage.fade_out,
                    extensions: usage.extensions.clone(),
                },
            );
        }
        root.events(source)?;
        root.finish(&source.id)?;
        self.motion_properties.insert(
            source.id.clone(),
            MotionProperties {
                name: source.name.clone(),
                fade_in: source.fade_in,
                fade_out: source.fade_out,
                track_order: source.track_order.clone(),
                track_properties,
                skeletal_binding: source.skeletal_binding.clone(),
                extensions: source.extensions.clone(),
                meta_extensions: source.meta_extensions.clone(),
                opaque_source_ids: source.opaque_source_ids.clone(),
                opaque_source_content_hash: source.opaque_source_content_hash.clone(),
            },
        );
        Ok(())
    }
}

impl DocumentState {
    pub fn function_data(&self) -> Result<FunctionData, Status> {
        let mut data = FunctionData {
            catalog: self.content.function_wiring.catalog.clone(),
            character_instance: CHARACTER_INSTANCE.into(),
            function_graph: FunctionGraph {
                functions: self
                    .content
                    .function_library
                    .iter()
                    .map(|(id, def)| (id.clone(), (**def).clone()))
                    .collect(),
                instances: BTreeMap::new(),
            },
            motion_instances: self.motion_order().to_vec(),
            motion_properties: BTreeMap::new(),
            expressions: Vec::new(),
            glues: Vec::new(),
            offscreens: Vec::new(),
        };
        let mut root = Root::new(&mut data.function_graph, CHARACTER_INSTANCE);
        for id in self.parameter_order() {
            let (input, driver) = self.character_input(id).unwrap();
            root.input(input, driver);
        }
        macro_rules! shape {
            ($source:expr,$kind:ident) => {{
                let source = $source;
                root.output(
                    &source.call,
                    FunctionDef::$kind(source.definition.clone()),
                    source.export(),
                    &source.application,
                )?;
            }};
        }
        for id in self.binding_order() {
            let source = self.mesh_shape(id).unwrap();
            root.output(
                &source.call,
                FunctionDef::Table(source.definition.clone()),
                source.export(),
                &source.application,
            )?;
            if !self
                .content
                .function_wiring
                .roots
                .get(CHARACTER_INSTANCE)
                .is_some_and(|r| r.projected.contains_key(id))
            {
                let Target::MeshDomain { mesh_id } = &source.application.target else {
                    unreachable!()
                };
                for (e, a) in source.ports.edges(id, mesh_id) {
                    root.definition.outputs.push(e);
                    root.instance.applications.push(a);
                }
            }
        }
        for id in self.scene_binding_order() {
            match self.scene_function(id).unwrap() {
                SceneFunction::Part(f) => shape!(f, PartGrid),
                SceneFunction::Properties(f) => {
                    shape!(f, Table);
                    if !self
                        .content
                        .function_wiring
                        .roots
                        .get(CHARACTER_INSTANCE)
                        .is_some_and(|r| r.projected.contains_key(id))
                    {
                        for (e, a) in f.ports.group_edges(&f.application) {
                            root.definition.outputs.push(e);
                            root.instance.applications.push(a);
                        }
                    }
                }
            }
        }
        for id in self.blend_key_table_order() {
            let f = self.weight_function(id).unwrap();
            root.call(&f.call, FunctionDef::SampleWeights(f.definition.clone()))?;
        }
        for id in self.blend_constraint_order() {
            let f = self.constraint_function(id).unwrap();
            root.call(&f.call, FunctionDef::WeightConstraint(f.definition.clone()))?;
        }
        for id in self.blend_binding_order() {
            shape!(self.delta_function(id).unwrap(), Delta);
        }
        for record in self.content.glues.ordered() {
            let source = record.source().unwrap();
            data.glues.push(StaticGlue {
                id: source.id.clone(),
                runtime_id: source.runtime_id.clone(),
                name: source.name.clone(),
                mesh_a_id: source.mesh_a_id.clone(),
                mesh_b_id: source.mesh_b_id.clone(),
                pairs: source.pairs.clone(),
                intensity: source.intensity,
            });
            if let Some(f) = &source.function {
                shape!(f, GlueGrid);
            }
        }
        for id in self.offscreen_order() {
            let source = self.content.offscreens.get(id).unwrap().source().unwrap();
            data.offscreens.push(StaticOffscreen {
                id: id.clone(),
                runtime_id: source.runtime_id.clone(),
                name: source.name.clone(),
                enabled: source.enabled,
                blend_mode: source.blend_mode,
                flags: source.flags,
                masks: source.masks.clone(),
            });
            shape!(&source.function, MappedAppearance);
        }
        root.finish(&data.character_instance)?;
        for id in self.motion_order() {
            data.add_motion(self.motion_source(id).unwrap())?;
        }
        for id in self.expression_order() {
            let source = self.expression_motion_source(id);
            if let Some(instance) = source {
                // Private definitions must remain independently restorable.
                for usage in instance.tracks.iter() {
                    if data
                        .function_graph
                        .functions
                        .contains_key(&usage.call.function_id)
                    {
                        return Err(Status::error(
                            "CONFLICTING_FUNCTION",
                            &usage.call.function_id,
                        ));
                    }
                }
                data.add_motion(instance)?;
            }
            data.expressions.push(Expression {
                fields: self.expression_payload(id).unwrap(),
                source_instance: source.map(|s| s.id.clone()),
            });
        }
        self.content
            .function_wiring
            .merge(&mut data.function_graph)?;
        Ok(data)
    }
}
