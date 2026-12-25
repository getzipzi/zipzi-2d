use super::*;
use crate::state::{
    expression_source::ExpressionSource, glue_functions::GlueSource,
    shape_functions::OffscreenSource,
};
use std::sync::OnceLock;

fn invalid(id: &str) -> Status {
    Status::error("INVALID_FUNCTION_LAYOUT", id)
}

/// Restore published sources directly. The usual model validator still admits
/// the whole scene and its references before any snapshot becomes visible.
fn published<T: FunctionPayload>(source: T::Source) -> FunctionRecord<T> {
    FunctionRecord::Published {
        source: Arc::new(source),
        view: OnceLock::new(),
    }
}

macro_rules! install {
    ($builder:expr,$collection:ident,$kind:ident,$id:expr,$source:expr) => {{
        let id: String = $id;
        $builder.check_new_id(&id)?;
        $builder
            .touched
            .entry(RecordDomain::$kind)
            .or_default()
            .insert(id.clone());
        $builder.content.$collection.insert(id, published($source));
    }};
}

/// Roots produced by authoring have one export and application per visible
/// call. The weights feeding a delta are internal and have neither.
struct Root {
    function_id: String,
    inputs: Vec<Input>,
    drivers: BTreeMap<String, Driver>,
    calls: Vec<Call>,
    applications: std::vec::IntoIter<Application>,
}

impl Root {
    fn take(graph: &mut FunctionGraph, id: &str) -> Result<Self, Status> {
        let instance = graph.instances.remove(id).ok_or_else(|| invalid(id))?;
        let Some(FunctionDef::Composite(def)) = graph.functions.remove(&instance.function_id)
        else {
            return Err(invalid(id));
        };
        if def.outputs.len() != instance.applications.len()
            || def
                .outputs
                .iter()
                .zip(&instance.applications)
                .any(|(o, a)| o.id != a.output_id || o.call_id != a.id || a.id != o.id)
        {
            return Err(invalid(id));
        }
        Ok(Self {
            function_id: instance.function_id,
            inputs: def.inputs,
            drivers: instance.drivers,
            calls: def.calls,
            applications: instance.applications.into_iter(),
        })
    }

    fn application(&mut self, call: &Call) -> Result<Application, Status> {
        self.applications
            .next()
            .filter(|a| a.id == call.id)
            .ok_or_else(|| invalid(&call.id))
    }
}

impl FunctionData {
    /// Host-owned leaves and bindings can only enter through the stage
    /// registrations. This includes dormant definitions and templates.
    pub(super) fn check_ordinary_functions(&self) -> Result<(), Status> {
        let graph = &self.function_graph;
        if graph
            .instances
            .values()
            .flat_map(|i| i.drivers.values())
            .any(|d| {
                matches!(
                    d,
                    Driver::Cursor { .. }
                        | Driver::MotionEffect { .. }
                        | Driver::KeyedValue
                        | Driver::PhysicsInput { .. }
                        | Driver::PoseControl { .. }
                )
            })
            || graph.functions.values().any(|d| {
                matches!(
                    d,
                    FunctionDef::Mapping(_)
                        | FunctionDef::Constant(_)
                        | FunctionDef::PhysicsRig(_)
                        | FunctionDef::PoseGroup(_)
                        | FunctionDef::AutoEyeBlink(_)
                        | FunctionDef::RigSolver(_)
                )
            })
            || graph
                .instances
                .values()
                .flat_map(|i| &i.applications)
                .chain(self.catalog.values().flat_map(|t| &t.applications))
                .any(|a| {
                    matches!(
                        a.target,
                        Target::Rig { .. }
                            | Target::Cursor { .. }
                            | Target::Breath { .. }
                            | Target::EffectMember { .. }
                            | Target::Expression { .. }
                            | Target::Physics { .. }
                            | Target::Pose { .. }
                            | Target::PoseLink { .. }
                    )
                })
        {
            return Err(Status::error(
                "INVALID_PROJECT",
                "Stage functions require an owning registration",
            ));
        }
        Ok(())
    }

    fn validate(
        &self,
        scene: &OwnedDocument,
        rig: Option<&crate::skeleton::Skeleton>,
    ) -> Result<(), Status> {
        if self.character_instance != CHARACTER_INSTANCE
            || !scene.parameters.is_empty()
            || !scene.bindings.is_empty()
            || !scene.scene_bindings.is_empty()
            || !scene.blend_bindings.is_empty()
            || !scene.blend_key_tables.is_empty()
            || !scene.blend_constraints.is_empty()
            || !scene.glues.is_empty()
            || !scene.offscreens.is_empty()
            || !scene.expressions.is_empty()
            || !scene.motions.is_empty()
        {
            return Err(invalid("expected a static scene"));
        }
        self.validate_scene(&scene.meshes, &scene.parts, &scene.transforms, rig)
    }

    /// Check the final graph against the scene at both native file boundaries.
    /// Includes retained definitions that have no live authoring record.
    pub fn validate_scene(
        &self,
        meshes: &[crate::Mesh],
        parts: &[crate::Part],
        transforms: &[crate::Transform],
        rig: Option<&crate::skeleton::Skeleton>,
    ) -> Result<(), Status> {
        self.check_ordinary_functions()?;
        let graph = &self.function_graph;
        let root = graph
            .instances
            .get(&self.character_instance)
            .ok_or_else(|| invalid(&self.character_instance))?;
        let owners: HashMap<_, _> = root
            .applications
            .iter()
            .filter_map(|a| match &a.target {
                Target::Offscreen {
                    offscreen_id,
                    part_id,
                } => Some((offscreen_id, part_id)),
                _ => None,
            })
            .collect();
        let offscreens = self
            .offscreens
            .iter()
            .map(|o| {
                let part_id = owners.get(&o.id).ok_or_else(|| invalid(&o.id))?;
                Ok(Offscreen {
                    id: o.id.clone(),
                    part_id: (*part_id).clone(),
                    ..Default::default()
                })
            })
            .collect::<Result<Vec<_>, Status>>()?;
        let glues = self
            .glues
            .iter()
            .map(|g| Glue {
                id: g.id.clone(),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let ranges = self
            .motion_properties
            .iter()
            .filter_map(|(id, props)| {
                let instance = graph.instances.get(id)?;
                Some((
                    instance.function_id.as_str(),
                    props.meta_extensions.source_key_range()?,
                ))
            })
            .collect();
        FunctionPlan::compile_with_ranges(
            graph,
            &self.character_instance,
            &self.motion_instances,
            SceneTargets {
                meshes,
                parts,
                transforms,
                glues: &glues,
                offscreens: &offscreens,
                rig,
            },
            &ranges,
        )?;
        Ok(())
    }

    pub(in crate::state) fn install(
        mut self,
        builder: &mut DocumentBuilder,
        scene: &OwnedDocument,
    ) -> Result<BTreeMap<String, FunctionDef>, Status> {
        self.validate(scene, builder.content.rig())?;
        let (wiring, memberships) = FunctionWiring::split(&mut self)?;
        builder.content.function_wiring = Arc::new(wiring);
        self.install_character(builder, memberships)?;
        let mut definitions = BTreeMap::new();
        for id in std::mem::take(&mut self.motion_instances) {
            let previous = definitions.len();
            let source = self.take_motion(&id, &mut definitions, false)?;
            builder.content.has_linked_curves |= definitions.len() - previous
                < source.tracks.standard().count()
                || source.tracks.iter().any(|u| !u.key_aliases.is_empty());
            install!(builder, motions, Motion, id, source);
        }
        for asset in std::mem::take(&mut self.expressions) {
            let id = asset.fields.id.clone();
            let scene =
                match asset.source_instance {
                    None => None,
                    Some(instance) if instance == id => Some(Arc::new(published(
                        self.take_motion(&instance, &mut definitions, true)?,
                    ))),
                    _ => return Err(invalid(&id)),
                };
            install!(
                builder,
                expressions,
                Expression,
                id,
                ExpressionSource::from_payload(asset.fields, scene, None)
            );
        }
        if !self.motion_properties.is_empty() || !self.function_graph.instances.is_empty() {
            return Err(invalid("unowned instance"));
        }
        Ok(self.function_graph.functions)
    }

    fn install_character(
        &mut self,
        builder: &mut DocumentBuilder,
        mut memberships: BTreeMap<String, MeshPorts>,
    ) -> Result<(), Status> {
        let graph = &mut self.function_graph;
        let mut root = Root::take(graph, &self.character_instance)?;
        if root.function_id != self.character_instance {
            return Err(invalid(&root.function_id));
        }
        for input in std::mem::take(&mut root.inputs) {
            let parameter = input
                .parameter(&root.drivers[&input.id])
                .ok_or_else(|| invalid(&input.id))?;
            builder.create_parameter(parameter)?;
        }
        let mut glues = HashMap::new();
        let mut offscreens = HashMap::new();
        let mut used = HashMap::new();
        for call in &root.calls {
            if memberships.contains_key(&call.id) {
                *used.entry(call.function_id.clone()).or_insert(0usize) += 1;
            }
        }
        for call in std::mem::take(&mut root.calls) {
            let id = call.id.clone();
            if let Some(ports) = memberships.remove(&id) {
                let count = used.get_mut(&call.function_id).unwrap();
                *count -= 1;
                let Some(FunctionDef::Table(definition)) = (if *count == 0 {
                    graph.functions.remove(&call.function_id)
                } else {
                    graph.functions.get(&call.function_id).cloned()
                }) else {
                    return Err(invalid(&call.function_id));
                };
                let application = root.application(&call)?;
                let shape = MeshFunction {
                    definition,
                    call,
                    application,
                    ports,
                };
                install!(builder, bindings, Binding, id, shape);
                continue;
            }
            let body = graph
                .functions
                .remove(&call.function_id)
                .ok_or_else(|| invalid(&call.function_id))?;
            macro_rules! shape {
                ($definition:expr) => {{
                    let application = root.application(&call)?;
                    ShapeFunction {
                        definition: $definition,
                        call,
                        application,
                    }
                }};
            }
            match body {
                FunctionDef::PartGrid(definition) => install!(
                    builder,
                    scene_bindings,
                    SceneBinding,
                    id,
                    SceneFunction::Part(shape!(definition))
                ),
                FunctionDef::WarpGrid(definition) => install!(
                    builder,
                    scene_bindings,
                    SceneBinding,
                    id,
                    SceneFunction::Warp(shape!(definition))
                ),
                FunctionDef::RotationGrid(definition) => install!(
                    builder,
                    scene_bindings,
                    SceneBinding,
                    id,
                    SceneFunction::Rotation(shape!(definition))
                ),
                FunctionDef::BoneGrid(definition) => install!(
                    builder,
                    scene_bindings,
                    SceneBinding,
                    id,
                    SceneFunction::Bone(shape!(definition))
                ),
                FunctionDef::SampleWeights(definition) => install!(
                    builder,
                    blend_key_tables,
                    BlendKeyTable,
                    id,
                    WeightFunction { definition, call }
                ),
                FunctionDef::WeightConstraint(definition) => install!(
                    builder,
                    blend_constraints,
                    BlendConstraint,
                    id,
                    WeightFunction { definition, call }
                ),
                FunctionDef::Delta(definition) => install!(
                    builder,
                    blend_bindings,
                    BlendBinding,
                    id,
                    shape!(definition)
                ),
                FunctionDef::GlueGrid(definition) => {
                    let f = shape!(definition);
                    if !matches!(&f.application.target,Target::Glue{glue_id} if *glue_id==id) {
                        return Err(invalid(&id));
                    }
                    glues.insert(id, f);
                }
                FunctionDef::MappedAppearance(definition) => {
                    let f = shape!(definition);
                    if !matches!(&f.application.target,Target::Offscreen{offscreen_id,..} if *offscreen_id==id)
                    {
                        return Err(invalid(&id));
                    }
                    offscreens.insert(id, f);
                }
                _ => return Err(invalid(&id)),
            }
        }
        if root.applications.len() != 0 {
            return Err(invalid(&root.function_id));
        }
        for g in std::mem::take(&mut self.glues) {
            install!(
                builder,
                glues,
                Glue,
                g.id.clone(),
                GlueSource {
                    function: glues.remove(&g.id),
                    id: g.id,
                    runtime_id: g.runtime_id,
                    name: g.name,
                    mesh_a_id: g.mesh_a_id,
                    mesh_b_id: g.mesh_b_id,
                    pairs: g.pairs,
                    intensity: g.intensity,
                }
            );
        }
        for o in std::mem::take(&mut self.offscreens) {
            let function = offscreens.remove(&o.id).ok_or_else(|| invalid(&o.id))?;
            install!(
                builder,
                offscreens,
                Offscreen,
                o.id,
                OffscreenSource {
                    function,
                    runtime_id: o.runtime_id,
                    name: o.name,
                    enabled: o.enabled,
                    blend_mode: o.blend_mode,
                    flags: o.flags,
                    masks: o.masks
                }
            );
        }
        if !glues.is_empty() || !offscreens.is_empty() {
            return Err(invalid("missing static target"));
        }
        Ok(())
    }

    fn take_motion(
        &mut self,
        id: &str,
        definitions: &mut BTreeMap<String, Arc<FunctionDef>>,
        private: bool,
    ) -> Result<MotionSource, Status> {
        let graph = &mut self.function_graph;
        let mut root = Root::take(graph, id)?;
        let mut props = self
            .motion_properties
            .remove(id)
            .ok_or_else(|| invalid(id))?;
        if root.inputs.len() != 1 || root.inputs[0].id != "time" {
            return Err(invalid(id));
        }
        let time = root.inputs.remove(0);
        let driver = root.drivers.remove(&time.id).ok_or_else(|| invalid(id))?;
        if !matches!(driver, Driver::Clock { .. }) {
            return Err(invalid(id));
        }
        let mut curves = MotionTracks::default();

        let mut event_stream = None;
        for call in std::mem::take(&mut root.calls) {
            let application = root.application(&call)?;
            if let Some(track) = props.track_properties.remove(&application.id) {
                let body = graph.functions.get(&call.function_id);
                if matches!(body, Some(FunctionDef::Curve(_)) if application.target.skeletal_channel().is_some())
                    || matches!(body, Some(FunctionDef::Timeline(t)) if !matches!(t, Timeline::Events(_)))
                {
                    if track != TrackProperties::default() || event_stream.is_some() {
                        return Err(invalid(&application.id));
                    }
                    let definition = graph.functions.remove(&call.function_id).unwrap();
                    curves.uses.push(Arc::new(TrackUse {
                        call,
                        application,
                        definition: Arc::new(definition),
                        key_aliases: Default::default(),
                        fade_in: None,
                        fade_out: None,
                        extensions: Default::default(),
                    }));
                    continue;
                }
                if event_stream.is_some() {
                    return Err(invalid(&application.id));
                }
                let definition = if let Some(curve) = definitions.get(&call.function_id) {
                    if private {
                        return Err(invalid(&call.function_id));
                    }
                    curve.clone()
                } else {
                    let Some(FunctionDef::Curve(curve)) = graph.functions.remove(&call.function_id)
                    else {
                        return Err(invalid(&call.function_id));
                    };
                    definitions
                        .entry(call.function_id.clone())
                        .or_insert_with(|| Arc::new(FunctionDef::Curve(curve)))
                        .clone()
                };
                let usage = TrackUse {
                    call,
                    application,
                    definition,
                    key_aliases: track.key_aliases,
                    fade_in: track.fade_in,
                    fade_out: track.fade_out,
                    extensions: track.extensions,
                };
                if !usage.key_aliases.is_empty()
                    && usage
                        .keys()
                        .filter(|id| usage.key_aliases.contains_key(*id))
                        .count()
                        != usage.key_aliases.len()
                {
                    return Err(invalid(&usage.application.id));
                }
                curves.uses.push(Arc::new(usage));
                continue;
            }
            match graph.functions.remove(&call.function_id) {
                Some(definition @ FunctionDef::Timeline(Timeline::Events(_)))
                    if event_stream.is_none() =>
                {
                    event_stream = Some(TrackUse {
                        call,
                        application,
                        definition: Arc::new(definition),
                        key_aliases: Default::default(),
                        fade_in: None,
                        fade_out: None,
                        extensions: Default::default(),
                    });
                }
                _ => return Err(invalid(&application.id)),
            }
        }
        if root.applications.len() != 0
            || !props.track_properties.is_empty()
            || (curves.iter().any(|u| !u.is_motion_channel()) && props.skeletal_binding.is_none())
        {
            return Err(invalid(id));
        }
        Ok(MotionSource {
            id: id.into(),
            function_id: root.function_id,
            time,
            driver,
            name: props.name,
            track_order: props.track_order,
            fade_in: props.fade_in,
            fade_out: props.fade_out,
            tracks: Arc::new(curves),
            event_stream,
            skeletal_binding: props.skeletal_binding,
            extensions: props.extensions,
            meta_extensions: props.meta_extensions,
            opaque_source_ids: props.opaque_source_ids,
            opaque_source_content_hash: props.opaque_source_content_hash,
        })
    }
}
