//! Preserve library definitions when detaching calls. Private binding grids
//! live only as long as their last owner or caller.
use super::*;

// Native binding writers allocate these names and ports. A custom name,
// different body kind or renamed port is not evidence of a private binding.
fn generated_binding(id: &str, body: &FunctionDef) -> bool {
    let Some((kind, owner)) = id.split_once('/') else {
        return false;
    };
    if !valid_uuid(owner) {
        return false;
    }
    match (kind, body) {
        ("mesh", FunctionDef::Table(t)) => {
            t.sampling == Sampling::Ordinary
                && t.outputs.iter().all(|(port, column)| match column {
                    Column::Positions { .. } => port == POSITIONS,
                    Column::OptionalOrder { .. } => port == ORDER,
                    Column::Scalar {
                        unit: Unit::Ratio, ..
                    } => COMPONENTS.contains(&port.as_str()),
                    _ => false,
                })
        }
        ("scene", FunctionDef::PartGrid(g)) => g.output_id == "draw_order",
        ("scene", FunctionDef::WarpGrid(g)) => g.output_id == "warp",
        ("scene", FunctionDef::RotationGrid(g)) => g.output_id == "rotation",
        ("scene", FunctionDef::BoneGrid(g)) => g.output_id == "local",
        ("weights", FunctionDef::SampleWeights(g)) => g.output_id == "weights",
        ("constraint", FunctionDef::WeightConstraint(g)) => g.output_id == "factor",
        ("delta", FunctionDef::Delta(g)) => g.output_id == "delta",
        ("glue", FunctionDef::GlueGrid(g)) => g.output_id == "intensity",
        ("offscreen", FunctionDef::MappedAppearance(g)) => g.output_id == "appearance",
        _ => false,
    }
}

impl Content {
    // Direct bindings have already been split out of the library, including
    // shared mesh tables. Check the remaining callers even in dormant graphs.
    fn collect_unused_bindings(&mut self) {
        let mut unused: BTreeSet<_> = self
            .function_library
            .iter()
            .filter(|(id, body)| generated_binding(id, body))
            .map(|(id, _)| id.clone())
            .collect();
        if unused.is_empty() {
            return;
        }
        for id in self.function_wiring.catalog.keys() {
            unused.remove(id);
        }
        for root in self.function_wiring.roots.values() {
            for call in root.calls.values() {
                unused.remove(&call.function_id);
            }
        }
        for body in self.function_library.values() {
            if let FunctionDef::Composite(root) = body.as_ref() {
                for call in &root.calls {
                    unused.remove(&call.function_id);
                }
            }
        }
        if !unused.is_empty() {
            let library = Arc::make_mut(&mut self.function_library);
            for id in unused {
                library.remove(&id);
            }
        }
    }

    pub(in crate::state) fn retain_unbound(&mut self, base: &DocumentState, writes: &WriteSet) {
        let mut removed = BTreeMap::new();
        let mut attached = BTreeSet::new();
        macro_rules! keep {
            ($source:expr,$kind:ident) => {{
                let source = $source;
                removed.insert(
                    source.call.function_id.clone(),
                    FunctionDef::$kind(source.definition.clone()),
                );
            }};
        }
        for write in writes.records() {
            use RecordDomain::*;
            let id = &write.id;
            match write.domain {
                Motion | Expression => {
                    let (old, new) = if write.domain == Motion {
                        (
                            base.motion_source(id),
                            self.motions.get(id).and_then(FunctionRecord::source),
                        )
                    } else {
                        (
                            base.expression_motion_source(id),
                            self.expressions
                                .get(id)
                                .and_then(FunctionRecord::source)
                                .and_then(|s| s.scene.as_ref())
                                .and_then(|s| s.source()),
                        )
                    };
                    if let Some(source) = new {
                        if old.is_none() {
                            attached.insert(source.function_id.as_str());
                        }
                        if old.is_none_or(|old| !Arc::ptr_eq(&old.curves, &source.curves)) {
                            attached
                                .extend(source.curves.iter().map(|u| u.call.function_id.as_str()));
                        }
                        attached.extend(timelines(source).map(|u| u.call.function_id.as_str()));
                    }
                    if let Some(old) = old {
                        retain_motion(&mut removed, old, new);
                        if new.is_none() && base.function_calls(id).next().is_some() {
                            if let Some(root) = base
                                .function_program()
                                .and_then(|p| p.graph().functions.get(&old.function_id))
                            {
                                removed.insert(old.function_id.clone(), root.clone());
                            }
                        }
                    }
                }
                Glue => {
                    if let Some(f) = self
                        .glues
                        .get(id)
                        .and_then(FunctionRecord::source)
                        .and_then(|s| s.function.as_ref())
                    {
                        attached.insert(f.call.function_id.as_str());
                    } else if let Some(f) = base.glue_grid(id) {
                        keep!(f, GlueGrid);
                    }
                }
                _ if write.change == RecordChange::Created => {
                    if !self.function_library.is_empty() {
                        let call = match write.domain {
                            Binding => &self.bindings.get(id).unwrap().source().unwrap().call,
                            SceneBinding => {
                                match self.scene_bindings.get(id).unwrap().source().unwrap() {
                                    SceneFunction::Part(f) => &f.call,
                                    SceneFunction::Warp(f) => &f.call,
                                    SceneFunction::Rotation(f) => &f.call,
                                    SceneFunction::Bone(f) => &f.call,
                                }
                            }
                            BlendKeyTable => {
                                &self
                                    .blend_key_tables
                                    .get(id)
                                    .unwrap()
                                    .source()
                                    .unwrap()
                                    .call
                            }
                            BlendConstraint => {
                                &self
                                    .blend_constraints
                                    .get(id)
                                    .unwrap()
                                    .source()
                                    .unwrap()
                                    .call
                            }
                            BlendBinding => {
                                &self.blend_bindings.get(id).unwrap().source().unwrap().call
                            }
                            Offscreen => {
                                &self
                                    .offscreens
                                    .get(id)
                                    .unwrap()
                                    .source()
                                    .unwrap()
                                    .function
                                    .call
                            }
                            _ => continue,
                        };
                        attached.insert(call.function_id.as_str());
                    }
                }
                _ if write.change != RecordChange::Deleted => {}
                Binding => keep!(base.mesh_shape(id).unwrap(), Table),
                SceneBinding => match base.scene_function(id).unwrap() {
                    SceneFunction::Part(f) => keep!(f, PartGrid),
                    SceneFunction::Warp(f) => keep!(f, WarpGrid),
                    SceneFunction::Rotation(f) => keep!(f, RotationGrid),
                    SceneFunction::Bone(f) => keep!(f, BoneGrid),
                },
                BlendKeyTable => keep!(base.weight_function(id).unwrap(), SampleWeights),
                BlendConstraint => keep!(base.constraint_function(id).unwrap(), WeightConstraint),
                BlendBinding => keep!(base.delta_function(id).unwrap(), Delta),
                Offscreen => keep!(base.offscreen_function(id).unwrap(), MappedAppearance),
                _ => {}
            }
        }
        // The same stable record can be reattached (e.g. the first event
        // after clearing a clip). Its live definition then owns the ID again.
        for id in attached {
            removed.remove(id);
            if self.function_library.contains_key(id) {
                Arc::make_mut(&mut self.function_library).remove(id);
            }
        }
        // A deleted occurrence does not release a definition still owned by
        // another mesh. A dormant library copy would shadow subsequent edits.
        if removed.values().any(|d| matches!(d, FunctionDef::Table(_))) {
            for shape in self.bindings.ordered().filter_map(FunctionRecord::source) {
                removed.remove(&shape.call.function_id);
            }
        }
        if !removed.is_empty() && self.has_linked_curves {
            for motion in self.motions.ordered().filter_map(FunctionRecord::source) {
                for usage in motion.curves.iter() {
                    removed.remove(&usage.call.function_id);
                }
            }
        }
        if !removed.is_empty() {
            Arc::make_mut(&mut self.function_library)
                .extend(removed.into_iter().map(|(id, def)| (id, Arc::new(def))));
        }
        if !Arc::ptr_eq(&self.function_library, &base.content.function_library)
            || !Arc::ptr_eq(&self.function_wiring, &base.content.function_wiring)
        {
            self.collect_unused_bindings();
        }
    }
}

fn timelines(source: &MotionSource) -> impl Iterator<Item = &TimelineUse> {
    source
        .skeletal
        .iter()
        .flat_map(|s| s.timelines.iter())
        .chain(&source.event_stream)
}

fn retain_motion(
    removed: &mut BTreeMap<String, FunctionDef>,
    old: &MotionSource,
    new: Option<&MotionSource>,
) {
    if new.is_none() {
        let mut root = Composite::default();
        root.inputs.push(old.time.clone());
        for curve in old.curves.iter() {
            root.calls.push(curve.call.clone());
            root.outputs.push(curve.export());
        }
        for timeline in timelines(old) {
            root.calls.push(timeline.call.clone());
            root.outputs.push(timeline.export());
        }
        removed.insert(old.function_id.clone(), FunctionDef::Composite(root));
    }
    if !new.is_some_and(|n| {
        Arc::ptr_eq(&n.curves, &old.curves)
            || n.curves
                .iter()
                .map(|c| &c.call.function_id)
                .eq(old.curves.iter().map(|c| &c.call.function_id))
    }) {
        let kept: BTreeSet<_> = new
            .into_iter()
            .flat_map(|n| n.curves.iter())
            .map(|u| &u.call.function_id)
            .collect();
        for u in old
            .curves
            .iter()
            .filter(|u| !kept.contains(&u.call.function_id))
        {
            removed.insert(
                u.call.function_id.clone(),
                FunctionDef::Curve((*u.definition).clone()),
            );
        }
    }
    if !new.is_some_and(|n| {
        timelines(n)
            .map(|t| &t.call.function_id)
            .eq(timelines(old).map(|t| &t.call.function_id))
    }) {
        let kept: BTreeSet<_> = new
            .into_iter()
            .flat_map(timelines)
            .map(|t| &t.call.function_id)
            .collect();
        for usage in timelines(old).filter(|t| !kept.contains(&t.call.function_id)) {
            removed.insert(
                usage.call.function_id.clone(),
                FunctionDef::Timeline((*usage.definition).clone()),
            );
        }
    }
}

/// Definition IDs and call IDs are scoped separately from instance IDs.
#[derive(Debug, PartialEq, Eq)]
pub enum FunctionReference<'a> {
    Instance(&'a str),
    Call { owner: &'a str, call: &'a str },
}

impl FunctionData {
    /// Include references from dormant composites, so the answer is the same
    /// before and after saving a project with no active uses of a definition.
    pub fn function_references(&self, id: &str) -> Vec<FunctionReference<'_>> {
        let mut references = Vec::new();
        for (instance, entry) in &self.function_graph.instances {
            if entry.function_id == id {
                references.push(FunctionReference::Instance(instance));
            }
        }
        for (owner, def) in &self.function_graph.functions {
            if let FunctionDef::Composite(root) = def {
                for call in &root.calls {
                    if call.function_id == id {
                        references.push(FunctionReference::Call {
                            owner,
                            call: &call.id,
                        });
                    }
                }
            }
        }
        references
    }

    pub fn remove_unreferenced_function(&mut self, id: &str) -> Result<FunctionDef, Status> {
        if !self.function_references(id).is_empty() {
            return Err(Status::error("FUNCTION_IN_USE", id));
        }
        self.function_graph
            .functions
            .remove(id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION", id))
    }
}
